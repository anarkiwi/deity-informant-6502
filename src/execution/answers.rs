//! Every call of an entry whatever its inputs answer: a search of the states a call may start
//! from, each bit of one known, an input's (any value) or free.
//!
//! A call is run once from each state, every bit labelled by [`Learn`]'s bit rules with what it
//! may depend on. A branch on an input's bit is followed both ways, the state at the branch a
//! state of the search too. An input's bit reaching any other transfer or an address is refused.
//! A bit is free until something needs it: where a free bit reaches an address or a transfer,
//! or a needed bit's next value, what it came from is needed from there on, and known. States
//! are met by their needed bits alone. A pass over every state in which nothing more came to be
//! needed is the proof: each call of any run starts from a state agreeing with one searched on
//! every needed bit, and does what that one's did.

use std::collections::VecDeque;

use crate::execution::compose::{regs, run_height, set_regs, Noted, Ram};
use crate::execution::flow::{Kind, FLOW};
use crate::execution::taint::{
    FxMap, FxSet, Learn, Observed, LOAD, PC_OUT, READ, REG, STACK_LOAD, STORE,
};
use jennings_core::access::Accesses;
use jennings_core::cpu::Cpu;
use jennings_core::flat::Digest;
use jennings_core::run::{returned, AddrSet, Stop};

const LOCS: usize = REG as usize + 16;
const SP: usize = 3;
/// The registers a state holds, by `PcodeVM` index: A, X, Y, SP and the flags but B.
const HELD: [usize; 10] = [0, 1, 2, SP, 8, 9, 10, 11, 13, 14];
const HELD_MASK: u32 = 0x6F0F;
/// A label's source marked as a gate an input's bit passed: known, it might stop the bit.
pub(crate) const GATE: u32 = 1 << 20;

/// Why no proof was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Input `input` decides the load (kind 0), store (1) or transfer (2) of the instruction
    /// at `at`.
    Decides { at: u16, kind: u8, input: u16 },
    /// The instruction at `at` loads `addr`, volatile and no input.
    Volatile { at: u16, addr: u16 },
    /// A call from some state ends so, its last instruction at `at`.
    Ends { at: u16, stop: Stop },
    /// More states than were asked for.
    States,
}

/// What a search is of: the calls of `pc` with `A = 0`, the `inputs` among the `volatile`.
pub struct Entry {
    pub pc: u16,
    pub max_cycles: u64,
    pub inputs: AddrSet,
    pub volatile: AddrSet,
}

/// What the calls from every state searched do.
pub struct Answered {
    pub noted: Noted,
    pub accesses: FxSet<u64>,
    pub edges: FxSet<u64>,
    /// The bytes stored, and those fetched, with some free bit: no bound on their values.
    pub loose: [FxSet<u16>; 2],
    /// Call states, states at a branch followed both ways, and passes.
    pub states: usize,
    pub forks: usize,
    pub passes: usize,
    /// The bits needed, by location.
    pub needed: Vec<(u32, u8)>,
}

impl Answered {
    /// Hold nothing, for one pass more.
    fn again(&mut self) {
        self.noted.clear();
        self.accesses.clear();
        self.edges.clear();
        self.loose.iter_mut().for_each(FxSet::clear);
        (self.states, self.forks) = (0, 0);
        self.passes += 1;
    }
}

/// A byte held: its value, its label, whether the call has stored it.
type Cell = (u8, u32, bool);

/// A state: the registers, their labels and each byte ever written, in the order of
/// [`Search::written`]; one past the end is as the image has it.
#[derive(Clone)]
struct Node {
    cpu: Cpu,
    regs: [u32; 16],
    cells: Vec<Cell>,
}

/// What came of running a call on.
enum Way {
    /// On to the next state of the worklist.
    On,
    /// The pass is to be begun again, more being needed.
    Again,
}

struct Search<'e> {
    entry: &'e Entry,
    limit: usize,
    image: Box<[u8; 0x10000]>,
    ram: Ram,
    learn: Learn,
    base: u8,
    written: Vec<u16>,
    index: Vec<u32>,
    stored: Vec<bool>,
    need: Vec<u8>,
    grew: bool,
    met: FxSet<u128>,
    held: FxMap<(u32, u32), u32>,
    masks: Vec<Option<(u8, u8, bool)>>,
    buf: Vec<u8>,
    out: Answered,
}

/// The rows of a matrix for the bits `mask`.
fn rows(mask: u8) -> u64 {
    (0..8).fold(0, |m, i| m | ((mask as u64 >> i & 1) * 0xFF) << (8 * i))
}

/// `values` with every value agreeing with `v` but on the bits `any`.
fn admit(values: &mut [u64; 4], v: u8, any: u8) {
    let mut sub = any;
    loop {
        let w = v & !any | sub;
        values[w as usize >> 6] |= 1 << (w & 63);
        if sub == 0 {
            return;
        }
        sub = (sub - 1) & any;
    }
}

impl Search<'_> {
    /// `(input's bits, free bits, whether a gate let an input's through)` of label `l`.
    fn masks(&mut self, l: u32) -> (u8, u8, bool) {
        if l as usize >= self.masks.len() {
            self.masks.resize(l as usize + 1, None);
        }
        if let Some(m) = self.masks[l as usize] {
            return m;
        }
        let (mut any, mut free, mut gated) = (0, 0, false);
        for &(loc, m) in self.learn.labels().of(l) {
            let bits = (0..8).fold(0, |b, i| b | ((m >> (8 * i) & 0xFF != 0) as u8) << i);
            if loc & GATE != 0 {
                gated = true;
            } else if loc < REG && self.entry.inputs.contains(loc as u16) {
                any |= bits;
            } else {
                free |= bits;
            }
        }
        let got = (any, free & !any, gated);
        self.masks[l as usize] = Some(got);
        got
    }

    /// Need what bits `bits` of label `l` come from, by its gates alone where `gates`; whether
    /// that is more than was needed.
    fn demand(&mut self, l: u32, bits: u8, gates: bool) -> bool {
        let mut more = false;
        for &(loc, m) in self.learn.labels().of(l) {
            let at = loc & !GATE;
            if gates && loc == at || at < REG && self.entry.inputs.contains(at as u16) {
                continue;
            }
            let m = m & rows(bits);
            let from = (0..8).fold(0u8, |o, i| o | (m >> (8 * i)) as u8);
            more |= from & !self.need[at as usize] != 0;
            self.need[at as usize] |= from;
        }
        if more {
            self.renew();
        }
        more
    }

    /// Meet no state met before, what tells states apart having grown.
    fn renew(&mut self) {
        self.grew = true;
        self.met.clear();
        self.held.clear();
    }

    fn write(&mut self, a: u16) {
        if self.index[a as usize] == u32::MAX && !self.entry.volatile.contains(a) {
            self.index[a as usize] = self.written.len() as u32;
            self.written.push(a);
            self.renew();
        }
    }

    /// Whether the state now held, at a branch or (`!fork`) at a call's start, is new.
    fn meets(&mut self, cpu: &Cpu, fork: bool) -> bool {
        let mut buf = std::mem::take(&mut self.buf);
        buf.clear();
        buf.push(fork as u8);
        buf.extend(cpu.pc.to_le_bytes());
        let held = regs(cpu);
        for r in HELD {
            let (any, free, _) = self.masks(self.learn.label(REG + r as u32));
            buf.extend([held[r] & !(any | free), any, free]);
        }
        for k in 0..self.written.len() {
            let a = self.written[k];
            let (any, free, _) = self.masks(self.learn.label(a as u32));
            let v = self.ram.0[a as usize] & !(any | free);
            buf.extend([v, any, free, (fork && self.stored[a as usize]) as u8]);
        }
        let mut h = Digest::new();
        for c in buf.chunks(16) {
            let mut block = [0; 16];
            block[..c.len()].copy_from_slice(c);
            h.block(&block, 0);
        }
        let key = h.finish(buf.len() as u64);
        self.buf = buf;
        self.met.insert(key)
    }

    fn save(&self, cpu: &Cpu) -> Node {
        let cell = |&a: &u16| {
            let i = a as usize;
            (self.ram.0[i], self.learn.label(a as u32), self.stored[i])
        };
        Node {
            cpu: cpu.clone(),
            regs: std::array::from_fn(|r| self.learn.label(REG + r as u32)),
            cells: self.written.iter().map(cell).collect(),
        }
    }

    fn load(&mut self, n: &Node) -> Cpu {
        for k in 0..self.written.len() {
            let a = self.written[k];
            let (v, l, s) = n
                .cells
                .get(k)
                .map_or((self.image[a as usize], 0, false), |&c| c);
            self.ram.0[a as usize] = v;
            self.stored[a as usize] = s;
            self.learn.set_label(a as u32, l);
        }
        for (r, &l) in n.regs.iter().enumerate() {
            self.learn.set_label(REG + r as u32, l);
        }
        n.cpu.clone()
    }

    /// The label at a call's start of `loc`, which the call before left labelled `l`: an
    /// input's where needed, free where not.
    fn start_label(&mut self, loc: u32, l: u32) -> u32 {
        if let Some(&s) = self.held.get(&(loc, l)) {
            return s;
        }
        let need = self.need[loc as usize];
        let entry = self.entry;
        let labels = self.learn.labels();
        let known: Vec<(u32, u64)> = labels
            .of(l)
            .iter()
            .filter(|e| e.0 < REG && entry.inputs.contains(e.0 as u16))
            .map(|&(i, m)| (i, m & rows(need)))
            .collect();
        let known = labels.intern(known);
        let free = labels.single(loc);
        let free = labels.intern(
            labels
                .of(free)
                .iter()
                .map(|e| (e.0, e.1 & rows(!need)))
                .collect(),
        );
        let s = labels.union(known, free);
        self.held.insert((loc, l), s);
        s
    }

    /// The location of the `k`th byte of a state: its registers, then the bytes written.
    fn place(&self, k: usize) -> u32 {
        let register = |r: &usize| REG + *r as u32;
        let byte = || self.written[k - HELD.len()] as u32;
        HELD.get(k).map_or_else(byte, register)
    }

    /// Go from a call's end to the next one's start; whether the pass goes on.
    fn turn(&mut self) -> Way {
        for k in 0..self.written.len() + HELD.len() {
            let loc = self.place(k);
            let (l, need) = (self.learn.label(loc), self.need[loc as usize]);
            if l == 0 || need == 0 {
                continue;
            }
            let (any, free, gated) = self.masks(l);
            if gated && any & need != 0 && self.demand(l, any & need, true) {
                return Way::Again;
            }
            if free & need != 0 {
                self.demand(l, free & need, false);
            }
        }
        for k in 0..self.written.len() + HELD.len() {
            let loc = self.place(k);
            let l = self.start_label(loc, self.learn.label(loc));
            self.learn.set_label(loc, l);
            if loc < REG {
                self.stored[loc as usize] = false;
            }
        }
        Way::On
    }

    /// Take the driver's start of a call: the return pushed, A and PC set.
    fn enter(&mut self, cpu: &mut Cpu) {
        for byte in [0x00, 0x01] {
            let a = 0x100 | cpu.sp as u16;
            self.write(a);
            self.ram.0[a as usize] = byte;
            self.learn.set_label(a as u32, 0);
            cpu.sp = cpu.sp.wrapping_sub(1);
        }
        cpu.a = 0;
        cpu.pc = self.entry.pc;
        self.learn.set_label(REG, 0);
        self.learn.set_label(REG + SP as u32, 0);
    }

    /// Note the instruction `cpu` is at: its place in the call and the values of its bytes.
    fn fetch(&mut self, cpu: &Cpu, prev: Option<u16>) {
        if let Some(p) = prev {
            self.out.edges.insert((p as u64) << 16 | cpu.pc as u64);
        }
        let entry = self.base.wrapping_sub(2);
        self.out.noted.heights.insert(run_height(cpu, entry));
        let op = self.ram.0[cpu.pc as usize] as usize;
        for j in 0..self.out.noted.ops.length[op].max(1) as u16 {
            let a = cpu.pc.wrapping_add(j);
            let (any, free, _) = self.masks(self.learn.label(a as u32));
            let n = &mut self.out.noted;
            let operand = j > 0 && n.ops.addressing[op];
            n.kind[a as usize] |= 1 | (!operand as u8) << 1 | ((j == 0) as u8) << 2;
            admit(&mut n.fetched[a as usize], self.ram.0[a as usize], any);
            if free != 0 {
                self.out.loose[1].insert(a);
            }
        }
    }

    /// Take what the instruction at `at` did: the bytes it loaded and stored, and what its
    /// addresses and its transfer depend on.
    fn settle(&mut self, at: u16) -> Result<Way, Refused> {
        self.learn.finish();
        for k in 0..self.learn.touched().len() {
            let (kind, c, _) = self.learn.touched()[k];
            let a = c as u16;
            if matches!(kind, LOAD | STACK_LOAD | READ) {
                if self.entry.volatile.contains(a) && !self.entry.inputs.contains(a) {
                    return Err(Refused::Volatile { at, addr: a });
                }
                if kind == LOAD && !self.stored[a as usize] {
                    self.out.noted.early[a as usize] = true;
                }
                continue;
            }
            self.write(a);
            self.stored[a as usize] |= kind == STORE;
            let (any, free, _) = self.masks(self.learn.label(a as u32));
            admit(
                &mut self.out.noted.stored[a as usize],
                self.ram.0[a as usize],
                any,
            );
            if free != 0 {
                self.out.loose[0].insert(a);
            }
        }
        for (kind, l) in self.learn.hits() {
            let (any, _, gated) = self.masks(l);
            if any == 0 {
                self.demand(l, 0xFF, false);
            } else if gated && self.demand(l, 0xFF, true) {
                return Ok(Way::Again);
            } else {
                let labels = self.learn.labels();
                let of = labels.of(l).iter().map(|e| e.0);
                let input = |s: &u32| *s < REG && self.entry.inputs.contains(*s as u16);
                let input = of.into_iter().find(input).unwrap_or(0) as u16;
                return Err(Refused::Decides { at, kind, input });
            }
        }
        Ok(Way::On)
    }

    /// Run the call held at `cpu` to its end, leaving in `left` the other side of each new
    /// branch on an input; whether it got there, or met a state already searched.
    fn call(&mut self, cpu: &mut Cpu, left: &mut Vec<Node>) -> Result<Option<bool>, Refused> {
        let end = cpu.cycles + self.entry.max_cycles;
        let mut prev = None;
        let (mut log, mut bases) = (Vec::new(), Vec::new());
        self.learn.rest();
        let got = loop {
            if cpu.sp >= self.base {
                break match returned(cpu, self.base as i32) {
                    Stop::Sp => Ok(Some(true)),
                    stop => Err(Refused::Ends {
                        at: prev.unwrap_or(cpu.pc),
                        stop,
                    }),
                };
            }
            let stop = match () {
                _ if cpu.jammed => Some(Stop::Jam),
                _ if cpu.cycles >= end => Some(Stop::Cycles),
                _ => None,
            };
            if let Some(stop) = stop {
                break Err(Refused::Ends {
                    at: prev.unwrap_or(cpu.pc),
                    stop,
                });
            }
            self.fetch(cpu, prev);
            let pc = cpu.pc;
            let f = &FLOW[self.ram.0[pc as usize] as usize];
            if f.kind == Kind::Branch {
                let by = f.outs.iter().find(|o| o.0 == PC_OUT).map_or(0, |o| o.1);
                let flag = REG + by.trailing_zeros();
                let l = self.learn.label(flag);
                let (any, _, gated) = self.masks(l);
                if any != 0 {
                    if gated && self.demand(l, 0xFF, true) {
                        break Ok(None);
                    }
                    if !self.meets(cpu, true) {
                        break Ok(Some(false));
                    }
                    self.out.forks += 1;
                    if self.out.states + self.out.forks > self.limit {
                        break Err(Refused::States);
                    }
                    self.learn.set_label(flag, 0);
                    let to =
                        |v| std::array::from_fn(|r| if REG + r as u32 == flag { v } else { 0 });
                    set_regs(cpu, by, to(1));
                    left.push(self.save(cpu));
                    set_regs(cpu, by, to(0));
                }
            }
            let mut acc = Accesses::with_bases(&mut self.ram, None);
            (acc.log, acc.bases) = (std::mem::take(&mut log), std::mem::take(&mut bases));
            cpu.step(&mut Observed {
                inner: &mut acc,
                eng: &mut self.learn,
            });
            (log, bases) = (acc.log, acc.bases);
            prev = Some(pc);
            match self.settle(pc) {
                Ok(Way::On) => (),
                Ok(Way::Again) => break Ok(None),
                Err(e) => break Err(e),
            }
        };
        self.out.accesses.extend(log.iter().copied());
        let n = &mut self.out.noted;
        n.placed.add(&log, &bases, &self.image[..], &n.slots);
        got
    }

    /// Search every state from `start`, those of the first `calls` calls where given; whether
    /// nothing came to be needed on the way.
    fn pass(&mut self, start: &Cpu, calls: Option<usize>) -> Result<bool, Refused> {
        self.grew = false;
        self.met.clear();
        self.ram.0.copy_from_slice(&self.image[..]);
        let mut cpu = self.load(&Node {
            cpu: start.clone(),
            regs: [0; 16],
            cells: Vec::new(),
        });
        if matches!(self.turn(), Way::Again) {
            return Ok(false);
        }
        cpu.pc = self.entry.pc;
        self.meets(&cpu, false);
        let mut next = VecDeque::from([(self.save(&cpu), 0usize)]);
        while let Some((node, depth)) = next.pop_front() {
            if calls.is_some_and(|c| depth >= c) {
                break;
            }
            self.out.states += 1;
            if self.out.states + self.out.forks > self.limit {
                return Err(Refused::States);
            }
            let mut left = Vec::new();
            let mut cpu = self.load(&node);
            self.enter(&mut cpu);
            loop {
                match self.call(&mut cpu, &mut left) {
                    Err(e) if self.grew && e != Refused::States => return Ok(false),
                    Err(e) => return Err(e),
                    Ok(None) => return Ok(false),
                    Ok(Some(false)) => (),
                    Ok(Some(true)) => {
                        if matches!(self.turn(), Way::Again) {
                            return Ok(false);
                        }
                        cpu.pc = self.entry.pc;
                        if self.meets(&cpu, false) {
                            next.push_back((self.save(&cpu), depth + 1));
                        }
                    }
                }
                let Some(node) = left.pop() else { break };
                cpu = self.load(&node);
            }
        }
        Ok(!self.grew)
    }
}

/// What the calls of `entry` from `ram` and `cpu` do whatever its inputs answer, of the first
/// `calls` where given: every state of at most `limit`; `noted` takes what a run shows.
pub fn answered(
    entry: &Entry,
    ram: Box<[u8; 0x10000]>,
    cpu: Cpu,
    noted: Noted,
    limit: usize,
    calls: Option<usize>,
) -> Result<Answered, Refused> {
    debug_assert_eq!(HELD.iter().fold(0, |m, r| m | 1u32 << r), HELD_MASK);
    let mut s = Search {
        limit,
        image: ram.clone(),
        ram: Ram(ram),
        learn: Learn::answering(entry.inputs.clone()),
        base: cpu.sp,
        written: Vec::new(),
        index: vec![u32::MAX; 0x10000],
        stored: vec![false; 0x10000],
        need: vec![0; LOCS],
        grew: false,
        met: FxSet::default(),
        held: FxMap::default(),
        masks: Vec::new(),
        buf: Vec::new(),
        out: Answered {
            noted,
            accesses: FxSet::default(),
            edges: FxSet::default(),
            loose: Default::default(),
            states: 0,
            forks: 0,
            passes: 1,
            needed: Vec::new(),
        },
        entry,
    };
    while !s.pass(&cpu, calls)? {
        s.out.again();
    }
    let needed = (0..LOCS as u32).filter(|&l| s.need[l as usize] != 0);
    s.out.needed = needed.map(|l| (l, s.need[l as usize])).collect();
    Ok(s.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::planned::tests::noted;

    /// The calls of `code` at `$1000`, `$C020` an input among the volatile `$C000`-`$C0FF`.
    fn search(code: &[u8], limit: usize) -> Result<Answered, Refused> {
        let mut ram = Box::new([0; 0x10000]);
        ram[0x1000..0x1000 + code.len()].copy_from_slice(code);
        let of = |lo: u16, hi: u16| (lo..hi).collect::<AddrSet>();
        let entry = Entry {
            pc: 0x1000,
            max_cycles: 1000,
            inputs: of(0xC020, 0xC021),
            volatile: of(0xC000, 0xC100),
        };
        let cpu = Cpu {
            sp: 0xFD,
            ..Cpu::default()
        };
        answered(&entry, ram, cpu, noted(), limit, None)
    }

    /// `LDA $20 ; BEQ $1007 ; STA $C001 ; $1007 LDA $C020 ; STA $20 ; RTS`
    const LATER: &[u8] = &[
        0xA5, 0x20, 0xF0, 0x03, 0x8D, 0x01, 0xC0, 0xAD, 0x20, 0xC0, 0x85, 0x20, 0x60,
    ];

    #[test]
    fn an_answer_kept_decides_a_later_call_both_ways() {
        let got = search(LATER, 100).ok().unwrap();
        for pc in [0x1004u64, 0x1007] {
            assert!(got
                .edges
                .iter()
                .any(|e| e >> 16 & 0xFFFF == pc || e & 0xFFFF == pc));
        }
        assert!(got.needed.contains(&(0x20, 0xFF)));
        assert!(got.states >= 2 && got.forks >= 1 && got.passes >= 2);
    }

    #[test]
    fn a_limit_of_states_is_kept() {
        assert_eq!(search(LATER, 1).err(), Some(Refused::States));
    }

    #[test]
    fn what_an_answer_may_not_decide_is_named() {
        // LDX $C020 ; LDA $30,X ; RTS
        let load = search(&[0xAE, 0x20, 0xC0, 0xB5, 0x30, 0x60], 100);
        let decides = Refused::Decides {
            at: 0x1003,
            kind: 0,
            input: 0xC020,
        };
        assert_eq!(load.err(), Some(decides));
        // LDA $C030 ; RTS
        let other = Refused::Volatile {
            at: 0x1000,
            addr: 0xC030,
        };
        assert_eq!(search(&[0xAD, 0x30, 0xC0, 0x60], 100).err(), Some(other));
        // LDA $C020 ; BMI $1007 ; $1005 BPL $1005 ; $1007 RTS
        let hangs = search(&[0xAD, 0x20, 0xC0, 0x30, 0x02, 0x10, 0xFE, 0x60], 100);
        assert!(matches!(
            hangs.err(),
            Some(Refused::Ends { at: 0x1005, .. })
        ));
    }
}

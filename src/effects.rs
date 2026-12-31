//! Structural effects for one NMOS instruction on the CPU-visible bus.

use crate::encoding::{CALL, INTERRUPT, PHP, PLP, VECTOR};
use crate::ir::{c, r, u};
use crate::{
    ind_hi, instantiate_bytes, reg, sem, Ctrl, Insn, Op, Opc, Slot, Space, Template, Vn,
    UNIQUE_SIZE,
};
use deity_informant_ir::{
    Access, Address, Direction, Instruction, InstructionEffects, Site, Span, Value,
};

/// Stateless decoder. The host owns mapping and backing-store selection.
pub struct Nmos;

const NONE: Vn = Vn::NONE;
const SP: Vn = r(reg::SP as u16);

struct Projection {
    ins: Insn,
    result: Instruction,
    next: u16,
}

fn address(space: &str, offset: u16) -> Address {
    Address {
        space: space.into(),
        offset: offset.into(),
    }
}

impl Projection {
    fn code(&self, offset: u8) -> Address {
        address(
            &self.result.site.pc.space,
            self.ins.pc.wrapping_add(offset.into()),
        )
    }

    fn value(&self, v: Vn) -> Value {
        let space = match v.space() {
            Space::Reg => "r",
            Space::Unique => "u",
            Space::Const => "c",
            Space::Ram => "m",
        };
        Value {
            space: space.into(),
            offset: v.off().into(),
            width: v.size() as u16,
            origins: v.slot().offsets().iter().map(|&i| self.code(i)).collect(),
        }
    }

    fn access(&mut self, direction: Direction, role: &str, at: Vn) {
        let operation = self.result.operations.len() as u32;
        let ordinal = self
            .result
            .accesses
            .last()
            .filter(|a| a.operation == operation)
            .map_or(0, |a| a.ordinal + 1);
        let addr = self.value(at);
        let constant = (at.space() == Space::Const).then_some(at.off() as u16);
        let low = self.ins.b1;
        let word = u16::from_le_bytes([low, self.ins.b2]);
        let indexed = |base, reg, modulus| (base, Some(self.value(r(reg as u16))), modulus);
        let (base, index, modulus) = match role {
            "stack" => indexed(Some(0x100), reg::SP, 256),
            "pointer-low" | "pointer-high"
                if sem::OPCODES[self.ins.opcode as usize].1 == "indx" =>
            {
                let byte = low.wrapping_add(u8::from(role == "pointer-high"));
                indexed(Some(byte.into()), reg::X, 256)
            }
            "pointer-low" | "pointer-high" if self.ins.ctrl() != Ctrl::Brk => (constant, None, 256),
            "data" if !sem::Sem::of(self.ins.opcode).role.wild => {
                match sem::OPCODES[self.ins.opcode as usize].1 {
                    "zpx" => indexed(Some(low.into()), reg::X, 256),
                    "zpy" => indexed(Some(low.into()), reg::Y, 256),
                    "absx" => indexed(Some(word), reg::X, 65536),
                    "absy" => indexed(Some(word), reg::Y, 65536),
                    "indy" => indexed(None, reg::Y, 65536),
                    _ => (constant, None, 65536),
                }
            }
            _ => (constant, None, 65536),
        };
        let space = if direction == Direction::Fetch {
            &self.result.site.pc.space
        } else {
            "m"
        };
        self.result.accesses.push(Access {
            operation,
            ordinal,
            direction,
            role: role.into(),
            width: 1,
            address: addr,
            modulus: Some(modulus),
            base: base.map(|offset| address(space, offset)),
            index,
            backing: None,
        });
    }

    fn emit(&mut self, op: Op, aux: Option<u64>) {
        self.result.operations.push(deity_informant_ir::Op {
            opcode: op.opc,
            inputs: op.inputs().iter().map(|&v| self.value(v)).collect(),
            output: (!op.out.is_none()).then(|| self.value(op.out)),
            aux,
        });
    }

    fn template(&mut self, ops: &[Op], code: u8) {
        let role = &sem::Sem::of(code).role;
        let mut pointer = if matches!(role.mode, "indx" | "indy") {
            2
        } else {
            0
        };
        for (&op, &dummy) in ops.iter().zip(sem::bus_slots(code)) {
            if matches!(op.opc, Opc::Load | Opc::Store) {
                let kind = if dummy {
                    "dummy"
                } else if pointer > 0 {
                    pointer -= 1;
                    if pointer == 1 {
                        "pointer-low"
                    } else {
                        "pointer-high"
                    }
                } else if role.stack.is_some() {
                    "stack"
                } else {
                    "data"
                };
                let dir = if op.opc == Opc::Load {
                    Direction::Read
                } else {
                    Direction::Write
                };
                self.access(dir, kind, op.ins[0]);
            }
            self.emit(op, None);
        }
    }

    fn temp(&mut self, opc: Opc, size: u8, a: Vn, b: Vn) -> Vn {
        self.next -= 1;
        let out = u(self.next, size);
        self.emit(Op::new(opc, out, a, b), None);
        out
    }

    fn discard(&mut self, at: Vn, predicate: Vn) {
        self.access(Direction::Read, "dummy", at);
        self.emit(Op::new(Opc::Load, NONE, at, predicate), None);
    }

    fn load(&mut self, at: Vn, role: &str) -> Vn {
        self.access(Direction::Read, role, at);
        self.temp(Opc::Load, 1, at, NONE)
    }

    fn stack(&mut self) -> Vn {
        let offset = self.temp(Opc::IntZext, 2, SP, NONE);
        self.temp(Opc::IntOr, 2, offset, c(0x100, 2))
    }

    fn push_word(&mut self, word: u16) {
        for byte in word.to_be_bytes() {
            let at = self.stack();
            self.access(Direction::Write, "stack", at);
            self.emit(Op::new(Opc::Store, NONE, at, c(byte.into(), 1)), None);
            self.emit(Op::new(Opc::IntSub, SP, SP, c(1, 1)), None);
        }
    }

    fn pull(&mut self) -> Vn {
        self.emit(Op::new(Opc::IntAdd, SP, SP, c(1, 1)), None);
        let at = self.stack();
        self.load(at, "stack")
    }

    fn word(&mut self, lo: Vn, hi: Vn) -> Vn {
        let l = self.temp(Opc::IntZext, 2, lo, NONE);
        let h = self.temp(Opc::IntZext, 2, hi, NONE);
        let shifted = self.temp(Opc::IntLeft, 2, h, c(8, 1));
        self.temp(Opc::IntOr, 2, l, shifted)
    }

    fn transfer(&mut self) {
        let pc = self.ins.pc;
        let next = pc.wrapping_add(self.ins.length().into());
        let (op, a, b, target) = match self.ins.ctrl() {
            Ctrl::Next => (Opc::Branch, NONE, NONE, Some(next)),
            Ctrl::Jmp(t) => (Opc::Branch, NONE, NONE, Some(t)),
            Ctrl::Br {
                flag,
                pol,
                target,
                fall,
            } => {
                let taken = self.temp(Opc::IntEqual, 1, r(flag.into()), c(pol.into(), 1));
                self.discard(c(fall, 2), taken);
                if (target ^ fall) & 0xff00 != 0 {
                    self.discard(c(fall & 0xff00 | target & 255, 2), taken);
                }
                (Opc::CBranch, taken, NONE, Some(target))
            }
            Ctrl::Jsr(t) => {
                self.push_word(pc.wrapping_add(CALL.saved));
                (Opc::Call, c(next, 2), NONE, Some(t))
            }
            Ctrl::Rts | Ctrl::Rti => {
                let irq = self.ins.ctrl() == Ctrl::Rti;
                if irq {
                    self.template(Template::of(PLP).ops(), PLP);
                }
                let lo = self.pull();
                let hi = self.pull();
                let mut target = self.word(lo, hi);
                if !irq {
                    self.discard(target, NONE);
                    target = self.temp(Opc::IntAdd, 2, target, c(CALL.bias, 2));
                }
                (Opc::Return, target, NONE, None)
            }
            Ctrl::JmpInd(_) | Ctrl::Brk => {
                let (low, high) = if let Ctrl::JmpInd(w) = self.ins.ctrl() {
                    (
                        Vn::new(Space::Const, w, 2, Slot::Word),
                        Vn::new(Space::Const, ind_hi(w), 2, Slot::Word),
                    )
                } else {
                    self.push_word(pc.wrapping_add(INTERRUPT.saved));
                    self.template(Template::of(PHP).ops(), PHP);
                    self.emit(Op::new(Opc::Copy, r(reg::I as u16), c(1, 1), NONE), None);
                    (c(VECTOR[0], 2), c(VECTOR[1], 2))
                };
                let lo = self.load(low, "pointer-low");
                let hi = self.load(high, "pointer-high");
                (Opc::BranchInd, self.word(lo, hi), NONE, None)
            }
            Ctrl::Jam => (
                Opc::CallOther,
                c(pc, 2),
                c(self.ins.opcode.into(), 1),
                Some(self.ins.opcode.into()),
            ),
        };
        self.emit(Op::new(op, NONE, a, b), target.map(u64::from));
    }
}

impl InstructionEffects for Nmos {
    type Error = &'static str;
    fn effects(&self, site: &Site, bytes: &[u8]) -> Result<Instruction, Self::Error> {
        let pc = u16::try_from(site.pc.offset).map_err(|_| "PC outside address space")?;
        let &opcode = bytes.first().ok_or("missing opcode")?;
        let len = Template::of(opcode).len;
        let data = bytes.get(..len as usize).ok_or("truncated instruction")?;
        let mut ops = Vec::with_capacity(Template::of(opcode).n as usize);
        let ins = instantiate_bytes(
            pc,
            opcode,
            data.get(1).copied().unwrap_or(0),
            data.get(2).copied().unwrap_or(0),
            &mut ops,
        );
        let mut p = Projection {
            ins,
            next: UNIQUE_SIZE as u16,
            result: Instruction {
                site: site.clone(),
                bytes: vec![],
                operations: vec![],
                accesses: vec![],
            },
        };
        for i in 0..len {
            let at = p.code(i);
            if i == 0 || at.offset == 0 {
                p.result.bytes.push(Span {
                    start: at.clone(),
                    length: 1,
                });
            } else {
                p.result.bytes.last_mut().unwrap().length += 1;
            }
            p.access(
                Direction::Fetch,
                if i == 0 { "opcode" } else { "operand" },
                c(at.offset as u16, 2),
            );
        }
        if len == 1 && ins.ctrl() != Ctrl::Jam {
            p.discard(c(pc.wrapping_add(1), 2), NONE);
        }
        p.template(&ops, opcode);
        p.transfer();
        Ok(p.result)
    }
}

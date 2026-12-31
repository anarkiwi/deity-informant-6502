//! Execute the projected data operations and compare the complete reference bus trace.
use deity_informant_6502::{Bus, Cpu, Nmos, Op, Opc, Operands, Slot, Space, Vn};
use deity_informant_ir::{Address, Direction, InstructionEffects, Site, Value};

#[derive(Clone)]
struct Memory {
    data: Vec<u8>,
    log: Vec<(Direction, u16, u8)>,
}
impl Bus for Memory {
    fn read(&mut self, a: u16) -> u8 {
        let v = self.data[a as usize];
        self.log.push((Direction::Read, a, v));
        v
    }
    fn write(&mut self, a: u16, v: u8) {
        self.log.push((Direction::Write, a, v));
        self.data[a as usize] = v;
    }
    fn fetch(&mut self, a: u16) -> u8 {
        let v = self.data[a as usize];
        self.log.push((Direction::Fetch, a, v));
        v
    }
}

fn pack(value: Option<&Value>) -> Vn {
    let Some(v) = value else { return Vn::NONE };
    let space = match v.space.as_str() {
        "c" => Space::Const,
        "r" => Space::Reg,
        "u" => Space::Unique,
        "m" => Space::Ram,
        _ => panic!("unexpected space"),
    };
    Vn::new(
        space,
        v.offset.try_into().unwrap(),
        v.width.try_into().unwrap(),
        Slot::Fixed,
    )
}

fn site(pc: u16) -> Site {
    Site {
        pc: Address {
            space: "code".into(),
            offset: pc.into(),
        },
        mapping: "flat".into(),
        variant: 0,
    }
}

#[test]
fn effects_replay_every_opcode() {
    let image: Vec<u8> = (0..65536).map(|a| (a ^ (a >> 8)) as u8).collect();
    for code in 0..=255u8 {
        for (pc, lo, hi, flags, sp) in [
            (0xfffe, 255, 0x12, 0, 0),
            (0xffff, 1, 0x34, 255, 255),
            (0x20fd, 1, 0x80, 0, 1),
            (0x20fd, 1, 0x80, 255, 254),
        ] {
            let mut mem = Memory {
                data: image.clone(),
                log: vec![],
            };
            let bytes = [code, lo, hi];
            let mut cpu = Cpu::new();
            cpu.pc = pc;
            cpu.set_status(flags);
            for (i, v) in [0x50, 1, 2, sp].into_iter().enumerate() {
                cpu.set_r(i, v);
            }
            for (i, b) in bytes.iter().enumerate() {
                mem.data[pc.wrapping_add(i as u16) as usize] = *b;
            }
            let mut other = mem.clone();
            let mut reference = Cpu::new();
            reference.set_reg(cpu.reg());
            reference.pc = pc;
            let jam = reference.step(&mut other).is_err();
            let effect = Nmos.effects(&site(pc), &bytes).unwrap();
            let mut accesses = effect.accesses.iter().peekable();
            while let Some(access) = accesses.next_if(|a| a.direction == Direction::Fetch) {
                mem.fetch(access.address.offset as u16);
            }
            let (end, body) = effect.operations.split_last().unwrap();
            let inputs = Operands::new(lo, hi);
            for (i, op) in body.iter().enumerate() {
                let before = mem.log.len();
                cpu.exec_ops(
                    &mut mem,
                    &[Op::new(
                        op.opcode,
                        pack(op.output.as_ref()),
                        pack(op.inputs.first()),
                        pack(op.inputs.get(1)),
                    )],
                    &inputs,
                );
                if matches!(op.opcode, Opc::Load | Opc::Store) {
                    let acc = accesses.next().unwrap();
                    assert_eq!(acc.operation as usize, i);
                    assert_eq!(acc.address, op.inputs[0]);
                    if let Some(&(direction, _, _)) = mem.log.get(before) {
                        assert_eq!(acc.direction, direction);
                    } else {
                        assert_eq!(op.inputs.len(), 2);
                        assert_eq!(acc.role, "dummy");
                    }
                }
            }
            assert!(accesses.next().is_none());
            let target = || end.aux.unwrap() as u16;
            let temp = || cpu.unique(end.inputs[0].offset as usize) as u16;
            let next = match end.opcode {
                Opc::Branch | Opc::Call => target(),
                Opc::CBranch if temp() != 0 => target(),
                Opc::CBranch => pc.wrapping_add(2),
                Opc::Return | Opc::BranchInd => temp(),
                Opc::CallOther => pc,
                _ => panic!("missing transfer"),
            };
            assert_eq!(jam, end.opcode == Opc::CallOther);
            assert_eq!(mem.log, other.log, "opcode {code:02x}");
            assert_eq!(
                (cpu.reg(), next),
                (reference.reg(), reference.pc),
                "opcode {code:02x}"
            );
        }
    }
}

#[test]
fn frame_layout_matches_control_transfers() {
    use deity_informant_6502::encoding::*;
    use deity_informant_6502::sem::OPCODES;
    for (op, mn, mode) in [
        (LDX_ABS, "LDX", "abs"),
        (STX_ABS, "STX", "abs"),
        (TSX, "TSX", "impl"),
        (TXS, "TXS", "impl"),
        (PHP, "PHP", "impl"),
        (PLP, "PLP", "impl"),
        (RTS, "RTS", "impl"),
        (JSR, "JSR", "abs"),
        (BRK, "BRK", "impl"),
    ] {
        assert_eq!(OPCODES[op as usize], (mn, mode));
    }
    for (op, frame) in [(JSR, CALL), (BRK, INTERRUPT)] {
        let ins = Nmos.effects(&site(0), &[op, 0, 0]).unwrap();
        let mut stack = ins.accesses.iter().filter(|a| a.role == "stack");
        assert_eq!(stack.clone().count(), frame.bytes as usize);
        let saved = std::array::from_fn(|_| {
            let access = stack.next().unwrap();
            assert_eq!(access.direction, Direction::Write);
            let byte = &ins.operations[access.operation as usize].inputs[1];
            assert_eq!(byte.space, "c");
            byte.offset as u8
        });
        assert_eq!(u16::from_be_bytes(saved), frame.saved);
        let transfer = ins.operations.last().unwrap();
        if transfer.opcode == Opc::Call {
            assert_eq!(transfer.inputs[0].offset as u16, frame.saved + frame.bias);
        } else {
            assert_eq!(frame.bias, 0);
            let vector: Vec<_> = ins
                .accesses
                .iter()
                .filter(|a| a.role.starts_with("pointer-"))
                .map(|a| a.address.offset as u16)
                .collect();
            assert_eq!(vector, VECTOR);
        }
    }
}

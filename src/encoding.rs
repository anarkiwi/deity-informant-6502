//! Opcode bytes and frame layouts for NMOS stack and control-flow operations.

pub const LDX_ABS: u8 = 0xae;
pub const STX_ABS: u8 = 0x8e;
pub const TSX: u8 = 0xba;
pub const TXS: u8 = 0x9a;
pub const PHP: u8 = 0x08;
pub const PLP: u8 = 0x28;
pub const RTS: u8 = 0x60;
pub const JSR: u8 = 0x20;
pub const BRK: u8 = 0x00;

/// Number of bytes pushed, PC increment before saving, and bias on return.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub bytes: u8,
    pub saved: u16,
    pub bias: u16,
}

pub const CALL: Frame = Frame {
    bytes: 2,
    saved: 2,
    bias: 1,
};
pub const INTERRUPT: Frame = Frame {
    bytes: 3,
    saved: 2,
    bias: 0,
};
/// Low and high bytes of the BRK/IRQ vector.
pub const VECTOR: [u16; 2] = [0xfffe, 0xffff];

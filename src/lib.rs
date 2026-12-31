//! NMOS instruction templates, register effects and reference execution.

pub mod decode;
pub mod encoding;
pub mod interp;
pub mod ir;
mod templates_gen;

pub use decode::{decode_range, instantiate, instantiate_bytes, MAX_OPS};
pub use interp::{ind_hi, reg, Bus, Cpu, Halt, Jam, Lead, RETURN};
pub use ir::{
    binop, Ctrl, CtrlKind, Insn, Op, Opc, OpcodeExt, Operands, Pen, PenKind, Slot, Space, Template,
    Vn, FILE, UNIQ_BASE,
};
pub use templates_gen::{BINDS, OPS, TEMPLATES, UNIQUE_SIZE};
mod names_gen;
#[cfg(feature = "python")]
mod python;
pub mod sem;

mod effects;
pub use effects::Nmos;

#[cfg(feature = "execution")]
pub mod execution;

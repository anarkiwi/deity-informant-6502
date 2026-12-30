//! What the answers of the reads of an entry's inputs decide over a number of its calls, and
//! what its calls do whatever they are.

use crate::execution::answers::{answered, Entry, Refused};
use crate::execution::taint::{of_inputs, FxSet, Learned};
use crate::execution::Ram;
use crate::python::execution::{cpu_of, noted_dict, noted_of};
use jennings_core::cpu::Cpu;
use jennings_core::run::{AddrSet, Stop};
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};

/// The ``(pc, kind, address, bits)`` an answer decides, and the memory and the devices a value
/// depending on one is stored to.
pub type Decided = (Vec<(u16, u8, u16, u8)>, Vec<u16>, Vec<u16>);

/// The [`Decided`] of what [`of_inputs`] gave.
pub fn decision((got, stop): (Learned, Stop)) -> PyResult<Decided> {
    if stop != Stop::Sp {
        return Err(PyRuntimeError::new_err("a call did not return"));
    }
    let site = |s: &u64| {
        let (at, kind) = ((s >> 28) as u16, (s >> 26 & 3) as u8);
        (at, kind, (s >> 8) as u16, *s as u8)
    };
    let sites = got.bit_sites.iter().map(site).collect();
    Ok((sites, got.carried, got.sent))
}

/// ``(decided, carried)`` of ``calls`` calls of ``pc`` with ``A = 0`` from the memory image ``ram`` and
/// ``regs`` ``(a, x, y, sp, p)``, each read of the half-open ``inputs`` answering any byte
/// (`crate::execution::taint::of_inputs`): the ``(pc, kind, address, bits)`` whose address of a
/// load (kind 0) or store (1) or whose next instruction (2) depends on those bits of an
/// input's answer, and the memory a value depending on one is stored to. With nothing decided
/// the calls run the same instructions on the same addresses whatever the inputs answer.
#[pyfunction]
#[allow(clippy::type_complexity)]
pub fn decided(
    py: Python<'_>,
    ram: &[u8],
    regs: (u8, u8, u8, u8, u8),
    pc: u16,
    max_cycles: u64,
    calls: usize,
    inputs: Vec<(u32, u32)>,
) -> PyResult<(Vec<(u16, u8, u16, u8)>, Vec<u16>)> {
    let ram: Box<[u8; 0x10000]> = ram
        .to_vec()
        .into_boxed_slice()
        .try_into()
        .map_err(|_| PyValueError::new_err("ram is 64 KiB"))?;
    let mut set = AddrSet::default();
    for (lo, hi) in inputs {
        set.insert_range(lo, hi);
    }
    let mut cpu = Cpu::new();
    (cpu.a, cpu.x, cpu.y, cpu.sp) = (regs.0, regs.1, regs.2, regs.3);
    cpu.set_p(regs.4);
    let (sites, carried, _) =
        decision(py.detach(|| of_inputs(cpu, &mut Ram(ram), pc, max_cycles, calls, set, None)))?;
    Ok((sites, carried))
}

/// The addresses of the half-open ``ranges``.
fn addresses(ranges: &[(u32, u32)]) -> AddrSet {
    let mut set = AddrSet::default();
    ranges.iter().for_each(|&(lo, hi)| set.insert_range(lo, hi));
    set
}

/// What the calls of ``pc`` with ``A = 0`` from ``ram`` and ``regs`` do whatever each read of the
/// half-open ``inputs`` answers (`crate::execution::answers`): every call, or the first ``calls``,
/// from at most ``limit`` states. A dict as ``Observation.noted`` gives, with ``accesses``,
/// ``edges`` (uint64 keys), ``loose`` (the bytes stored, and those fetched, whose values nothing
/// bounds) and the counts ``states``, ``forks``, ``passes`` and ``needed``; or
/// ``(why, at, kind or address or stop, input)`` where there is no proof: ``why`` ``"decides"``,
/// ``"volatile"``, ``"ends"`` or ``"states"``.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (ram, regs, pc, max_cycles, tables, inputs, volatile, limit, calls=None))]
pub fn answers<'py>(
    py: Python<'py>,
    ram: &[u8],
    regs: (u8, u8, u8, u8, u8),
    pc: u16,
    max_cycles: u64,
    tables: Vec<Bound<'py, PyAny>>,
    inputs: Vec<(u32, u32)>,
    volatile: Vec<(u32, u32)>,
    limit: usize,
    calls: Option<usize>,
) -> PyResult<Bound<'py, PyAny>> {
    let ram: Box<[u8; 0x10000]> = ram
        .to_vec()
        .into_boxed_slice()
        .try_into()
        .map_err(|_| PyValueError::new_err("ram is 64 KiB"))?;
    let entry = Entry {
        pc,
        max_cycles,
        inputs: addresses(&inputs),
        volatile: addresses(&[inputs, volatile].concat()),
    };
    let (cpu, noted) = (cpu_of(regs), noted_of(&tables)?);
    let got = match py.detach(|| answered(&entry, ram, cpu, noted, limit, calls)) {
        Ok(got) => got,
        Err(e) => {
            let why = match e {
                Refused::Decides { at, kind, input } => ("decides", at, kind.to_string(), input),
                Refused::Volatile { at, addr } => ("volatile", at, String::new(), addr),
                Refused::Ends { at, stop } => ("ends", at, format!("{stop:?}"), 0),
                Refused::States => ("states", pc, String::new(), 0),
            };
            return Ok(why.into_pyobject(py)?.into_any());
        }
    };
    let keys = |set: &FxSet<u64>| {
        let mut v: Vec<u64> = set.iter().copied().collect();
        v.sort_unstable();
        PyBytes::new(
            py,
            &v.iter().flat_map(|k| k.to_le_bytes()).collect::<Vec<u8>>(),
        )
    };
    let out: Bound<'py, PyDict> = noted_dict(py, &got.noted)?;
    out.set_item("accesses", keys(&got.accesses))?;
    out.set_item("edges", keys(&got.edges))?;
    let loose = got
        .loose
        .each_ref()
        .map(|s| s.iter().copied().collect::<Vec<u16>>());
    out.set_item("loose", (loose[0].clone(), loose[1].clone()))?;
    out.set_item("states", got.states)?;
    out.set_item("forks", got.forks)?;
    out.set_item("passes", got.passes)?;
    out.set_item("needed", got.needed)?;
    Ok(out.into_any())
}

use crate::hardware::soc::cpu::core::PrivilegeMode;
use crate::hardware::soc::cpu::core::Trap;
use crate::hardware::soc::cpu::core::cache::L1Cache;
use crate::hardware::soc::cpu::core::csr::CsrFile;
use crate::hardware::soc::cpu::core::mmu::{AccessType, Mmu};
use crate::hardware::soc::system_bus::{BusOwner, SystemBus};
use crate::hardware::soc::types::OpStatus;

use super::IfIdRegister;

pub fn execute(
    i_cache: &mut L1Cache,
    csr: &CsrFile,
    privilege_mode: PrivilegeMode,
    pc: u32,
    bus: &mut SystemBus,
    inject_nop: bool,
) -> Result<OpStatus<IfIdRegister>, Trap> {
    if inject_nop {
        return Ok(OpStatus::Complete(IfIdRegister {
            pc,
            instruction: 0x0000_0013,
        }));
    }

    let paddr = Mmu::translate(
        pc,
        AccessType::Instruction,
        privilege_mode,
        csr.satp,
        csr.mstatus,
        |addr| bus.read_paddr_u32_sync(addr),
    )?;

    if bus.is_mmio(pc) {
        return Err(Trap { cause: 1, tval: pc });
    }

    match i_cache.read(BusOwner::ICache, paddr, bus) {
        OpStatus::Busy => Ok(OpStatus::Busy),
        OpStatus::Complete(instruction) => Ok(OpStatus::Complete(IfIdRegister { pc, instruction })),
    }
}

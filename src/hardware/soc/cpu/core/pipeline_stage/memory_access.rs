use super::{ExMemRegister, MemWbRegister};

use crate::hardware::soc::cpu::core::cache::L1Cache;
use crate::hardware::soc::cpu::core::csr::CsrFile;
use crate::hardware::soc::cpu::core::mmu::{AccessType, Mmu};
use crate::hardware::soc::cpu::core::{PrivilegeMode, Trap};
use crate::hardware::soc::system_bus::{BusOwner, SystemBus};
use crate::hardware::soc::types::OpStatus;

pub fn execute(
    d_cache: &mut L1Cache,
    csr: &CsrFile,
    privilege_mode: PrivilegeMode,
    bus: &mut SystemBus,
    ex_mem_reg: ExMemRegister,
) -> Result<OpStatus<MemWbRegister>, Trap> {
    let control = ex_mem_reg.control;
    let vaddr = ex_mem_reg.alu_result;

    // 1. 특수 제어: D-Cache 플러시 요청 처리
    if control.is_fence {
        match d_cache.handle_flush(bus, BusOwner::DCache) {
            OpStatus::Busy => return Ok(OpStatus::Busy),
            OpStatus::Complete(_) => {
                d_cache.invalidate_all();
                return Ok(OpStatus::Complete(MemWbRegister {
                    control,
                    alu_result: vaddr,
                    mem_data: 0,
                    rd: ex_mem_reg.rd,
                }));
            }
        }
    }

    // 2. 메모리 접근이 없는 명령어 (ADD, SUB, CSR 등)
    if !control.mem_read && !control.mem_write {
        return Ok(OpStatus::Complete(MemWbRegister {
            control,
            alu_result: vaddr,
            mem_data: 0,
            rd: ex_mem_reg.rd,
        }));
    }

    // 3. 가상 주소 -> 물리 주소 변환 (MMU)
    let access_type = if control.mem_write {
        AccessType::Store
    } else {
        AccessType::Load
    };
    let paddr = Mmu::translate(
        vaddr,
        access_type,
        privilege_mode,
        csr.satp,
        csr.mstatus,
        |addr| bus.read_paddr_u32_sync(addr),
    )?;

    // 4. MMIO 라우팅 (캐시 우회)
    if bus.is_mmio(paddr) {
        let mem_data = if control.mem_write {
            let _ = bus.write_mmio(paddr, ex_mem_reg.rs2_data);
            0
        } else {
            bus.read_mmio(paddr)
        };

        return Ok(OpStatus::Complete(MemWbRegister {
            control,
            alu_result: vaddr,
            mem_data,
            rd: ex_mem_reg.rd,
        }));
    }

    // 5. 일반 메모리 접근 (D-Cache 및 DRAM)
    let cache_status = if control.mem_read {
        d_cache.read(BusOwner::DCache, paddr & !0b11, bus)
    } else {
        d_cache.write(
            paddr,
            ex_mem_reg.rs2_data,
            control.funct3,
            bus,
            BusOwner::DCache,
        )
    };

    match cache_status {
        OpStatus::Busy => Ok(OpStatus::Busy),
        OpStatus::Complete(raw_mem_data) => {
            let mem_data = if control.mem_read {
                apply_funct3_mask(paddr, raw_mem_data, control.funct3)
            } else {
                0
            };

            Ok(OpStatus::Complete(MemWbRegister {
                control,
                alu_result: vaddr,
                mem_data,
                rd: ex_mem_reg.rd,
            }))
        }
    }
}

fn apply_funct3_mask(addr: u32, raw_data: u32, funct3: u8) -> u32 {
    let bit_offset = (addr & 0b11) * 8;

    match funct3 {
        0x0 => ((raw_data >> bit_offset) as u8 as i8) as u32,
        0x1 => ((raw_data >> bit_offset) as u16 as i16) as u32,
        0x2 => raw_data,
        0x4 => ((raw_data >> bit_offset) as u8) as u32,
        0x5 => ((raw_data >> bit_offset) as u16) as u32,
        _ => raw_data,
    }
}

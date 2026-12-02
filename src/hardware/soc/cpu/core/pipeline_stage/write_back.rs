use super::MemWbRegister;
use crate::hardware::soc::cpu::core::register::RegisterFile;

pub fn execute(regs: &mut RegisterFile, retired_insts: &mut u64, mem_wb_reg: MemWbRegister) {
    if !mem_wb_reg.valid {
        return;
    }

    if mem_wb_reg.control.reg_write {
        let write_data = if mem_wb_reg.control.wb_src {
            mem_wb_reg.mem_data
        } else {
            mem_wb_reg.alu_result
        };
        regs.write(mem_wb_reg.rd, write_data);
    }

    *retired_insts += 1;
}

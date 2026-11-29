use super::MemWbRegister;
use crate::hardware::soc::cpu::core::register::RegisterFile;

pub fn execute(regs: &mut RegisterFile, retired_insts: &mut u64, mem_wb_reg: MemWbRegister) {
    let (control, alu_result, mem_data, rd) = (
        mem_wb_reg.control,
        mem_wb_reg.alu_result,
        mem_wb_reg.mem_data,
        mem_wb_reg.rd,
    );

    if control.reg_write {
        let write_data = if control.wb_src { mem_data } else { alu_result };
        regs.write(rd, write_data, true);
    }

    let is_valid_inst = control.alu_op.is_some()
        || control.reg_write
        || control.mem_write
        || control.branch
        || control.jump
        || control.is_ecall
        || control.is_mret
        || control.is_sret
        || control.is_csr
        || control.is_fence
        || control.is_fence_i;

    if is_valid_inst {
        *retired_insts += 1;
    }
}

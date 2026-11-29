use super::MemWbRegister;
use crate::hardware::soc::cpu::core::Core;

pub fn execute(cpu: &mut Core, mem_wb_reg: MemWbRegister) {
    let (control, alu_result, mem_data, rd) = (
        mem_wb_reg.control,
        mem_wb_reg.alu_result,
        mem_wb_reg.mem_data,
        mem_wb_reg.rd,
    );

    if control.reg_write {
        let write_data = match control.wb_src {
            false => alu_result,
            true => mem_data,
        };
        cpu.regs.write(rd, write_data, true);
    }

    // Default 버블(alu_op == None, 모든 제어 신호 false)을 제외한 유효 명령어만 카운트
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
        cpu.retired_insts += 1;
    }
}

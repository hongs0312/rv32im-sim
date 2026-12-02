use crate::hardware::clocked::Clocked;
use crate::hardware::soc::cpu::core::alu::types::{AluInputs, AluRequest};
use crate::hardware::soc::cpu::core::alu::{Alu, AluState};
use crate::hardware::soc::cpu::core::control::branch_controller::{BranchController, BranchInputs};
use crate::hardware::soc::cpu::core::control::forwarding_unit::{
    ForwardA, ForwardB, ForwardingUnit,
};
use crate::hardware::soc::cpu::core::control::{ControlSignals, SystemOp};
use crate::hardware::soc::cpu::core::csr::CsrFile;
use crate::hardware::soc::cpu::core::register::RegisterFile;
use crate::hardware::soc::cpu::core::{PrivilegeMode, Trap};
use crate::hardware::soc::types::OpStatus;

use super::{ExMemRegister, IdExRegister, MemWbRegister};

#[allow(clippy::too_many_arguments)]
pub fn execute(
    alu: &Alu,
    regs: &RegisterFile,
    csr: &mut CsrFile,
    privilege_mode: PrivilegeMode,
    id_ex_reg: IdExRegister,
    next_mem_wb_reg: &MemWbRegister,
    prev_mem_wb_reg: &MemWbRegister,
    is_mem_busy: bool,
) -> Result<(OpStatus<ExMemRegister>, AluState), Trap> {
    // 1. 버블(무효 슬롯) 조기 반환
    if !id_ex_reg.valid {
        let (_, next_alu_state) = alu.evaluate(&AluInputs {
            request: None,
            result_ready: !is_mem_busy,
            flush: false,
        });
        return Ok((OpStatus::Complete(ExMemRegister::default()), next_alu_state));
    }

    let (control, pc, rd, imm) = (id_ex_reg.control, id_ex_reg.pc, id_ex_reg.rd, id_ex_reg.imm);

    // 2. 데이터 포워딩 및 피연산자 선택
    let (rs1_val, rs2_val) =
        resolve_forwarded_operands(regs, &id_ex_reg, next_mem_wb_reg, prev_mem_wb_reg);
    let a = if control.alu_src_a { pc } else { rs1_val };
    let b = if control.alu_src_b {
        imm as u32
    } else {
        rs2_val
    };

    // 3. ALU 평가
    let request = control
        .alu_op
        .map(|operation| AluRequest { operation, a, b });

    let (alu_output, next_alu_state) = alu.evaluate(&AluInputs {
        request,
        result_ready: !is_mem_busy,
        flush: false,
    });

    let (raw_val, zero) = match (request, alu_output.result) {
        (Some(_), None) => return Ok((OpStatus::Busy, next_alu_state)),
        (Some(_), Some(res)) => (res.value, res.zero),
        (None, _) => (0, true),
    };

    // 4. 동기 예외(Trap) 및 CSR/ECALL 처리
    let alu_result = match control.system_op {
        SystemOp::Ecall => return Err(make_ecall_trap(privilege_mode)),
        SystemOp::Csr(csr_op) => execute_csr(csr, privilege_mode, &id_ex_reg, rs1_val, csr_op)?,
        _ if control.jump => pc.wrapping_add(4),
        _ => raw_val,
    };

    // 5. 분기/점프 타겟 판정
    let branch_target = BranchController::resolve_target(&BranchInputs {
        pc,
        imm: imm as u32,
        alu_out: raw_val,
        zero,
        funct3: control.funct3,
        is_branch: control.branch,
        is_jump: control.jump,
        is_jalr: control.is_jalr,
    });

    Ok((
        OpStatus::Complete(ExMemRegister {
            control,
            pc,
            branch_target,
            alu_result,
            rd,
            rs2_data: rs2_val,
            valid: true,
        }),
        next_alu_state,
    ))
}

fn resolve_forwarded_operands(
    regs: &RegisterFile,
    id_ex_reg: &IdExRegister,
    next_mem_wb_reg: &MemWbRegister,
    prev_mem_wb_reg: &MemWbRegister,
) -> (u32, u32) {
    let (forward_a, forward_b) =
        ForwardingUnit::get_forward_signals(id_ex_reg, next_mem_wb_reg, prev_mem_wb_reg);

    let wb_val = if prev_mem_wb_reg.control.wb_src {
        prev_mem_wb_reg.mem_data
    } else {
        prev_mem_wb_reg.alu_result
    };

    let rs1 = match forward_a {
        ForwardA::NoForward => regs.read(id_ex_reg.rs1),
        ForwardA::ForwardFromMem => {
            assert!(
                !next_mem_wb_reg.control.wb_src,
                "Load-Use Hazard Stall 누락"
            );
            next_mem_wb_reg.alu_result
        }
        ForwardA::ForwardFromWb => wb_val,
    };

    let rs2 = match forward_b {
        ForwardB::NoForward => regs.read(id_ex_reg.rs2),
        ForwardB::ForwardFromMem => {
            assert!(
                !next_mem_wb_reg.control.wb_src,
                "Load-Use Hazard Stall 누락"
            );
            next_mem_wb_reg.alu_result
        }
        ForwardB::ForwardFromWb => wb_val,
    };

    (rs1, rs2)
}

fn execute_csr(
    csr: &mut CsrFile,
    privilege_mode: PrivilegeMode,
    id_ex_reg: &IdExRegister,
    rs1_val: u32,
    csr_op: u8,
) -> Result<u32, Trap> {
    let control = id_ex_reg.control;
    let csr_addr = (id_ex_reg.imm & 0xFFF) as u16;
    let is_csrrw = (csr_op & 0b011) == 0b001;
    let is_write = is_csrrw || (id_ex_reg.rs1 != 0);

    let illegal_trap = || Trap {
        cause: 2,
        tval: reassemble_instruction(control, *id_ex_reg),
    };

    let old_val = csr
        .read(csr_addr, privilege_mode)
        .map_err(|_| illegal_trap())?;

    let src_val = if (csr_op & 0b100) != 0 {
        id_ex_reg.rs1 as u32
    } else {
        rs1_val
    };

    let new_val = match csr_op & 0b011 {
        0b001 => src_val,
        0b010 => old_val | src_val,
        0b011 => old_val & !src_val,
        _ => old_val,
    };

    if is_write {
        csr.write(csr_addr, new_val, privilege_mode)
            .map_err(|_| illegal_trap())?;
    }

    Ok(old_val)
}

fn make_ecall_trap(mode: PrivilegeMode) -> Trap {
    let cause = match mode {
        PrivilegeMode::User => 8,
        PrivilegeMode::Supervisor => 9,
        PrivilegeMode::Machine => 11,
    };
    Trap { cause, tval: 0 }
}

fn reassemble_instruction(control: ControlSignals, id_ex_reg: IdExRegister) -> u32 {
    let opcode = control.opcode as u32;
    let rd = id_ex_reg.rd as u32;
    let funct3 = control.funct3 as u32;
    let rs1 = id_ex_reg.rs1 as u32;
    let rs2 = id_ex_reg.rs2 as u32;
    let funct7 = control.funct7 as u32;

    (funct7 << 25) | (rs2 << 20) | (rs1 << 15) | (funct3 << 12) | (rd << 7) | opcode
}

use crate::hardware::clocked::Clocked;
use crate::hardware::soc::cpu::core::alu::types::{AluInputs, AluOperation, AluRequest};
use crate::hardware::soc::cpu::core::alu::AluState;
use crate::hardware::soc::cpu::core::control::ControlSignals;
use crate::hardware::soc::cpu::core::forwarding_unit::{ForwardA, ForwardB, ForwardingUnit};
use crate::hardware::soc::cpu::core::{Core, PrivilegeMode, Trap};
use crate::hardware::soc::types::OpStatus;

use super::{ExMemRegister, IdExRegister, MemWbRegister};

pub fn execute(
    core: &mut Core,
    id_ex_reg: IdExRegister,
    next_mem_wb_reg: &MemWbRegister,
    is_mem_busy: bool, // step_ex_stage에서 전달받음
) -> Result<(OpStatus<ExMemRegister>, AluState), Trap> {
    let (control, pc, rd, imm) = (id_ex_reg.control, id_ex_reg.pc, id_ex_reg.rd, id_ex_reg.imm);

    // 1. NOP(버블) 여부 판별
    let is_nop = !control.reg_write
        && !control.mem_write
        && !control.branch
        && !control.jump
        && !control.is_ecall
        && !control.is_mret
        && !control.is_sret
        && !control.is_csr
        && !control.is_fence
        && !control.is_fence_i;

    if is_nop {
        let (_, next_alu_state) = core.alu.evaluate(&AluInputs {
            request: None,
            result_ready: !is_mem_busy,
            flush: false,
        });
        return Ok((OpStatus::Complete(ExMemRegister::default()), next_alu_state));
    }

    // 2. 데이터 포워딩 및 피연산자 선택
    let (rs1_val, rs2_val) = resolve_forwarded_operands(core, &id_ex_reg, next_mem_wb_reg);
    let a = if control.alu_src_a { pc } else { rs1_val };
    let b = if control.alu_src_b {
        imm as u32
    } else {
        rs2_val
    };

    // 1. control.alu_op가 Option<AluOperation>인 경우 안전하게 매핑 (.unwrap() 제거)
    // control.alu_op는 u8이므로 디코딩 함수를 통해 AluOperation(또는 Option<AluOperation>)으로 변환
    let operation = AluOperation::decode(control.alu_op, control.funct3, control.funct7);

    let request = operation.map(|op| AluRequest {
        operation: op,
        a,
        b,
    });

    // 2. ALU 평가 (request가 None이면 ALU는 유휴 상태 유지 및 flush만 반영)
    let (alu_output, next_alu_state) = core.alu.evaluate(&AluInputs {
        request,
        result_ready: !is_mem_busy,
        flush: false,
    });

    // 3. ALU 요청을 보냈는데 결과가 아직 None이면 다중 사이클 연산 중이므로 Busy 반환
    let raw_val = match (request, alu_output.result) {
        (Some(_), None) => return Ok((OpStatus::Busy, next_alu_state)),
        (Some(_), Some(res)) => res.value, // 연산 완료
        (None, _) => {
            if !control.is_csr && !control.is_ecall && !control.is_mret && !control.is_sret && !control.is_fence && !control.is_fence_i {
                panic!(
                    "ALU 디코딩 누락! PC=0x{:08X}, opcode=0x{:02X}, alu_op=0b{:03b}, funct3=0x{:X}, funct7=0x{:X}",
                    pc, control.opcode, control.alu_op, control.funct3, control.funct7
                );
            }
            0
        },                    // CSR, ECALL, MRET 등 비-ALU 명령어
    };

    // let raw_val = raw_alu_res.value; // AluResult 내부 필드명에 맞게 조정
    let zero = raw_val == 0;
    let target_pc = if control.is_jalr {
        raw_val & !1
    } else {
        pc.wrapping_add(imm as u32)
    };

    // 4. 동기 예외(Trap) 및 CSR/ECALL 처리
    let alu_result = if control.is_ecall {
        return Err(make_ecall_trap(core.privilege_mode));
    } else if control.is_csr {
        execute_csr(core, &id_ex_reg, rs1_val)?
    } else if control.jump {
        pc.wrapping_add(4)
    } else {
        raw_val
    };

    Ok((
        OpStatus::Complete(ExMemRegister {
            control,
            pc,
            target_pc,
            zero,
            alu_result,
            rd,
            rs2_data: rs2_val,
        }),
        next_alu_state,
    ))
}

fn resolve_forwarded_operands(
    core: &Core,
    id_ex_reg: &IdExRegister,
    next_mem_wb_reg: &MemWbRegister,
) -> (u32, u32) {
    let (forward_a, forward_b) =
        ForwardingUnit::get_forward_signals(id_ex_reg, next_mem_wb_reg, &core.mem_wb_reg);

    let rs1 = match forward_a {
        ForwardA::NoForward => core.regs.read(id_ex_reg.rs1),
        ForwardA::ForwardFromMem => {
            assert!(
                !next_mem_wb_reg.control.wb_src,
                "Load-Use Hazard Stall 누락"
            );
            next_mem_wb_reg.alu_result
        }
        ForwardA::ForwardFromWb => {
            if core.mem_wb_reg.control.wb_src {
                core.mem_wb_reg.mem_data
            } else {
                core.mem_wb_reg.alu_result
            }
        }
    };

    let rs2 = match forward_b {
        ForwardB::NoForward => core.regs.read(id_ex_reg.rs2),
        ForwardB::ForwardFromMem => {
            assert!(
                !next_mem_wb_reg.control.wb_src,
                "Load-Use Hazard Stall 누락"
            );
            next_mem_wb_reg.alu_result
        }
        ForwardB::ForwardFromWb => {
            if core.mem_wb_reg.control.wb_src {
                core.mem_wb_reg.mem_data
            } else {
                core.mem_wb_reg.alu_result
            }
        }
    };

    (rs1, rs2)
}

fn execute_csr(core: &mut Core, id_ex_reg: &IdExRegister, rs1_val: u32) -> Result<u32, Trap> {
    let control = id_ex_reg.control;
    let csr_addr = (id_ex_reg.imm & 0xFFF) as u16;
    let is_csrrw = (control.csr_op & 0b011) == 0b001;
    let is_write = is_csrrw || (id_ex_reg.rs1 != 0);

    let illegal_trap = || Trap {
        cause: 2,
        tval: reassamble_instruction(control, *id_ex_reg),
    };

    let old_val = core
        .csr
        .read(csr_addr, core.privilege_mode)
        .map_err(|_| illegal_trap())?;

    let src_val = if (control.csr_op & 0b100) != 0 {
        id_ex_reg.rs1 as u32
    } else {
        rs1_val
    };

    let new_val = match control.csr_op & 0b011 {
        0b001 => src_val,
        0b010 => old_val | src_val,
        0b011 => old_val & !src_val,
        _ => old_val,
    };

    if is_write {
        core.csr
            .write(csr_addr, new_val, core.privilege_mode)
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

fn reassamble_instruction(control: ControlSignals, id_ex_reg: IdExRegister) -> u32 {
    let opcode = control.opcode as u32;
    let rd = id_ex_reg.rd as u32;
    let funct3 = control.funct3 as u32;
    let rs1 = id_ex_reg.rs1 as u32;
    let rs2 = id_ex_reg.rs2 as u32;
    let funct7 = control.funct7 as u32;

    (funct7 << 25) | (rs2 << 20) | (rs1 << 15) | (funct3 << 12) | (rd << 7) | opcode
}

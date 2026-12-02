use crate::hardware::soc::cpu::core::pipeline_stage::{IdExRegister, MemWbRegister};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardA {
    NoForward = 0,      // EX 단계에서 rs1에 대한 forwarding이 필요 없음
    ForwardFromMem = 1, // MEM 단계에서 rs1에 대한 forwarding 필요 (1 cycle 전)
    ForwardFromWb = 2,  // WB 단계에서 rs1에 대한 forwarding 필요 (2 cycle 전)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardB {
    NoForward = 0,      // EX 단계에서 rs2에 대한 forwarding이 필요 없음
    ForwardFromMem = 1, // MEM 단계에서 rs2에 대한 forwarding 필요 (1 cycle 전)
    ForwardFromWb = 2,  // WB 단계에서 rs2에 대한 forwarding 필요 (2 cycle 전)
}

pub struct ForwardingUnit;

impl ForwardingUnit {
    pub fn get_forward_signals(
        id_ex_reg: &IdExRegister,
        mem_reg: &MemWbRegister,
        wb_reg: &MemWbRegister,
    ) -> (ForwardA, ForwardB) {
        if !id_ex_reg.valid {
            return (ForwardA::NoForward, ForwardB::NoForward);
        }

        let can_forward_mem = mem_reg.valid && mem_reg.control.reg_write && mem_reg.rd != 0;
        let can_forward_wb = wb_reg.valid && wb_reg.control.reg_write && wb_reg.rd != 0;

        let forward_a = if can_forward_mem && mem_reg.rd == id_ex_reg.rs1 {
            ForwardA::ForwardFromMem
        } else if can_forward_wb && wb_reg.rd == id_ex_reg.rs1 {
            ForwardA::ForwardFromWb
        } else {
            ForwardA::NoForward
        };

        let forward_b = if can_forward_mem && mem_reg.rd == id_ex_reg.rs2 {
            ForwardB::ForwardFromMem
        } else if can_forward_wb && wb_reg.rd == id_ex_reg.rs2 {
            ForwardB::ForwardFromWb
        } else {
            ForwardB::NoForward
        };

        (forward_a, forward_b)
    }
}

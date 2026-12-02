use super::*;
use crate::hardware::soc::memory::{DRAM_BASE, Dram};
use crate::hardware::soc::system_bus::BusOwner;

const INST_LW_X2_0_X5: u32 = 0x0002_A103; // lw x2, 0(x5)
const INST_JAL_X1_0X100: u32 = 0x1000_00EF; // jal x1, +0x100

#[test]
fn resolve_redirect_defers_while_mem_busy() {
    let ex_reg = ExMemRegister {
        valid: true,
        ..Default::default()
    };

    let ex_out = ExStageOutput {
        next_reg: ex_reg,
        next_alu_state: AluState::default(),
        is_busy: false,
        branch_target: Some(DRAM_BASE + 0x100),
    };

    // MEM 스톨 중에는 EX 분기/JAL 리다이렉트를 보류해야 함
    assert_eq!(Core::resolve_redirect(None, &ex_out, true), None);

    // MEM 스톨이 해제되면 즉시 리다이렉트 확정
    assert_eq!(
        Core::resolve_redirect(None, &ex_out, false),
        Some(RedirectEvent::Branch(DRAM_BASE + 0x100))
    );
}

#[test]
fn resolve_redirect_defers_if_trap_during_ex_busy_but_not_mem_trap() {
    let ex_busy_out = ExStageOutput {
        next_reg: ExMemRegister::default(),
        next_alu_state: AluState::default(),
        is_busy: true,
        branch_target: None,
    };

    let if_trap = PendingTrap {
        trap: Trap { cause: 1, tval: 0 },
        epc: DRAM_BASE,
        flush: RedirectFlush::FromEx,
    };
    let mem_trap = PendingTrap {
        trap: Trap { cause: 5, tval: 0 },
        epc: DRAM_BASE,
        flush: RedirectFlush::FromMem,
    };

    assert_eq!(
        Core::resolve_redirect(Some(if_trap), &ex_busy_out, false),
        None
    );
    assert_eq!(
        Core::resolve_redirect(Some(mem_trap), &ex_busy_out, false),
        Some(RedirectEvent::Trap {
            trap: mem_trap.trap,
            epc: mem_trap.epc,
            flush: RedirectFlush::FromMem,
        })
    );
}

#[test]
fn jal_redirect_waits_for_mem_busy_and_preserves_link_register() {
    let mut dram = Dram::new(0x10000);
    let mut core = Core::new();
    core.regs.write(5, DRAM_BASE);

    // 1. EX/MEM에 콜드 D-Cache 미스를 유발할 LW x2, 0(x5) 배치
    let lw_id_ex = instruction_decode::execute(
        &core.regs,
        IfIdRegister {
            valid: true,
            pc: DRAM_BASE,
            instruction: INST_LW_X2_0_X5,
        },
    );
    let (OpStatus::Complete(lw_ex_mem), _) = execute::execute(
        &core.alu,
        &core.regs,
        &mut core.csr,
        core.privilege_mode,
        lw_id_ex,
        &MemWbRegister::default(),
        &MemWbRegister::default(),
        false,
    )
    .expect("LW EX stage should succeed") else {
        panic!("LW EX stage should complete in 1 cycle");
    };

    // 2. ID/EX에 JAL x1, +0x100 배치 (복귀 주소 = DRAM_BASE + 8, 타깃 = DRAM_BASE + 0x104)
    let jal_pc = DRAM_BASE + 4;
    let jal_id_ex = instruction_decode::execute(
        &core.regs,
        IfIdRegister {
            valid: true,
            pc: jal_pc,
            instruction: INST_JAL_X1_0X100,
        },
    );

    core.ex_mem_reg = lw_ex_mem;
    core.id_ex_reg = jal_id_ex;
    core.pc = DRAM_BASE + 8;

    // 첫 틱: D-Cache 미스(mem_busy) 발생 -> JAL 점프 보류, ID/EX 스톨 유지
    {
        dram.tick();
        let mut bus = SystemBus::new(BusOwner::None, &mut dram, &mut [], &mut []);
        core.tick(&mut bus);
    }
    assert_eq!(
        core.pc,
        DRAM_BASE + 8,
        "mem_busy 중에는 PC가 리다이렉트되면 안 됨"
    );
    assert!(core.id_ex_reg.valid);
    assert_eq!(core.id_ex_reg.pc, jal_pc);

    // D-Cache 채움 완료까지 진행 -> JAL 정상 리다이렉트 및 EX/MEM 통과 확인
    let expected_target = jal_pc + 0x100;
    let mut redirected = false;
    for _ in 0..64 {
        dram.tick();
        let mut bus = SystemBus::new(BusOwner::None, &mut dram, &mut [], &mut []);
        core.tick(&mut bus);
        if core.pc == expected_target {
            redirected = true;
            break;
        }
    }
    assert!(
        redirected,
        "mem_busy 해제 후 JAL 타깃으로 리다이렉트되어야 함"
    );
    assert!(core.ex_mem_reg.valid);
    assert_eq!(core.ex_mem_reg.rd, 1);

    // 2사이클 추가 진행 (EX/MEM -> MEM/WB -> WB) 후 x1에 복귀 주소(pc + 4) 기록 확인
    for _ in 0..2 {
        dram.tick();
        let mut bus = SystemBus::new(BusOwner::None, &mut dram, &mut [], &mut []);
        core.tick(&mut bus);
    }
    assert_eq!(
        core.regs.read(1),
        jal_pc + 4,
        "mem_busy 보류 후에도 JAL의 rd(pc + 4) 쓰기가 보존되어야 함"
    );
}

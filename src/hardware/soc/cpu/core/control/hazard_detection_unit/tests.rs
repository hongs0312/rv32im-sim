use super::*;

const INST_ADD_X3_X2_X0: u32 = 0x0001_01B3; // add x3, x2, x0 (rs1 = x2)
const INST_ADD_X3_X0_X2: u32 = 0x0020_01B3; // add x3, x0, x2 (rs2 = x2)
const INST_ADD_X3_X5_X6: u32 = 0x0062_81B3; // add x3, x5, x6 (의존성 없음)

fn make_load_id_ex(valid: bool, rd: u8, mem_read: bool) -> IdExRegister {
    let mut reg = IdExRegister {
        valid,
        rd,
        ..Default::default()
    };
    reg.control.mem_read = mem_read;
    reg
}

fn make_if_id(valid: bool, instruction: u32) -> IfIdRegister {
    IfIdRegister {
        valid,
        instruction,
        ..Default::default()
    }
}

#[test]
fn check_load_use_ignores_invalid_bubbles() {
    let valid_load = make_load_id_ex(true, 2, true);
    let invalid_load = make_load_id_ex(false, 2, true);
    let valid_use = make_if_id(true, INST_ADD_X3_X2_X0);
    let invalid_use = make_if_id(false, INST_ADD_X3_X2_X0);

    assert!(!HazardDetectionUnit::check_load_use(
        &invalid_load,
        &valid_use
    ));
    assert!(!HazardDetectionUnit::check_load_use(
        &valid_load,
        &invalid_use
    ));
}

#[test]
fn check_load_use_ignores_x0_and_non_load() {
    let load_x0 = make_load_id_ex(true, 0, true);
    let non_load = make_load_id_ex(true, 2, false);
    let use_x2 = make_if_id(true, INST_ADD_X3_X2_X0);

    assert!(!HazardDetectionUnit::check_load_use(&load_x0, &use_x2));
    assert!(!HazardDetectionUnit::check_load_use(&non_load, &use_x2));
}

#[test]
fn check_load_use_detects_rs1_and_rs2_only_when_valid() {
    let load_x2 = make_load_id_ex(true, 2, true);

    assert!(HazardDetectionUnit::check_load_use(
        &load_x2,
        &make_if_id(true, INST_ADD_X3_X2_X0),
    ));
    assert!(HazardDetectionUnit::check_load_use(
        &load_x2,
        &make_if_id(true, INST_ADD_X3_X0_X2),
    ));
    assert!(!HazardDetectionUnit::check_load_use(
        &load_x2,
        &make_if_id(true, INST_ADD_X3_X5_X6),
    ));
}

#[test]
fn resolve_redirect_from_ex_keeps_ex_mem_advancing() {
    let ctrl = HazardDetectionUnit::resolve(PipelineStalls::default(), RedirectFlush::FromEx);

    assert_eq!(
        ctrl,
        PipelineControl {
            advance_pc: false,
            if_id: LatchAction::Flush,
            id_ex: LatchAction::Flush,
            ex_mem: LatchAction::Advance,
            mem_wb: LatchAction::Advance,
        }
    );
}

#[test]
fn resolve_redirect_from_mem_flushes_ex_mem_too() {
    let ctrl = HazardDetectionUnit::resolve(PipelineStalls::default(), RedirectFlush::FromMem);

    assert_eq!(
        ctrl,
        PipelineControl {
            advance_pc: false,
            if_id: LatchAction::Flush,
            id_ex: LatchAction::Flush,
            ex_mem: LatchAction::Flush,
            mem_wb: LatchAction::Advance,
        }
    );
}

#[test]
fn resolve_mem_busy_stalls_upstream_and_flushes_mem_wb() {
    let stalls = PipelineStalls {
        mem_busy: true,
        ..Default::default()
    };
    let ctrl = HazardDetectionUnit::resolve(stalls, RedirectFlush::None);

    assert_eq!(
        ctrl,
        PipelineControl {
            advance_pc: false,
            if_id: LatchAction::Stall,
            id_ex: LatchAction::Stall,
            ex_mem: LatchAction::Stall,
            mem_wb: LatchAction::Flush,
        }
    );
}

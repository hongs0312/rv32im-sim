use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use std::path::Path;

use crate::RAM_SIZE;
use crate::hardware::Board;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    PowerOff(u32),
    InvalidPc(u32),
    InvalidMemAccess(u32),
    MaxSteps(u64),
}

/// 패닉이나 조기 반환 시에도 터미널 Raw Mode를 안전하게 복구하는 RAII 가드
struct RawModeGuard;

impl RawModeGuard {
    fn enable() -> Self {
        enable_raw_mode().expect("Failed to enable raw mode");
        Self
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

pub fn pipeline_simulation(
    mut board: Board,
    verbose: bool,
    max_steps: u64,
    csv_path: Option<&Path>,
) -> StopReason {
    println!("[3/3] 파이프라인 시뮬레이션 시작\n");
    println!("{:=^70}", " Simulation Running ");

    let mut cycle_count: u64 = 0;

    let reason = loop {
        if max_steps > 0 && cycle_count >= max_steps {
            println!("\n[경고] 최대 실행 클럭 수({max_steps})에 도달하여 종료합니다.");
            break StopReason::MaxSteps(max_steps);
        }

        // 외부 기기 syscon 종료 신호 검사 (sbi_shutdown)
        if board.syscon.is_halted {
            let code = board.syscon.exit_code;
            println!("\n{:=^70}", " System Power Off ");
            println!(">> Exit Code: {code}");
            println!(">> Total executed cycles: {cycle_count} cycles");
            break StopReason::PowerOff(code);
        }

        // [안전장치 1] PC 메모리 범위 이탈 확인
        let pc = board.pc();
        if !board.is_valid_mem_addr(pc, RAM_SIZE as u32) {
            println!("\n[경고] PC(0x{pc:08X})가 유효한 메모리(또는 MMIO) 범위를 벗어났습니다.");
            break StopReason::InvalidPc(pc);
        }

        // [안전장치 2] 유효한 Load/Store 물리 주소 범위 확인
        let ex_mem = &board.soc.cpu.core0.ex_mem_reg;
        if ex_mem.valid && (ex_mem.control.mem_read || ex_mem.control.mem_write) {
            let addr = ex_mem.alu_result;
            if !board.is_valid_mem_addr(addr, RAM_SIZE as u32) {
                println!("\n[경고] 잘못된 메모리 접근 감지 (주소: 0x{addr:08X}).");
                println!(">> Total executed cycles: {cycle_count} cycles");
                break StopReason::InvalidMemAccess(addr);
            }
        }

        if verbose {
            log_cycle_state(cycle_count, &board);
        }

        board.tick();
        cycle_count += 1;
    };

    // ROI 성능 요약 출력 및 CSV 저장
    board.soc.perf.print_summary();

    if let Some(path) = csv_path {
        match board.soc.perf.write_csv(path) {
            Ok(()) => println!(">> 성능 지표 CSV 저장 완료: {}", path.display()),
            Err(e) => eprintln!("[오류] CSV 저장 실패 ({}): {e}", path.display()),
        }
    }

    reason
}

pub fn os_simulation(mut board: Board, verbose: bool, max_steps: u64) -> StopReason {
    println!("[3/3] OS 파이프라인 시뮬레이션 시작\n");
    println!("{:=^70}", " OS Running ");

    let mut cycle_count: u64 = 0;
    let raw_mode = RawModeGuard::enable();

    let reason = loop {
        if max_steps > 0 && cycle_count >= max_steps {
            drop(raw_mode);
            println!("\n[경고] 최대 실행 클럭 수({max_steps})에 도달하여 종료합니다.");
            break StopReason::MaxSteps(max_steps);
        }

        if board.syscon.is_halted {
            // 배너 출력 전에 Raw Mode를 먼저 해제해야 줄바꿈(\n)이 정상 동작함
            drop(raw_mode);

            let code = board.syscon.exit_code;
            let core = &board.soc.cpu.core0;
            println!("\n{:=^70}", " System Power Off ");
            println!(">> Exit Code: {code}");
            println!(
                ">> [CSR Raw] mstatus: {:X?}, mie: {:X?}, mip: {:X?}",
                core.csr.read(0x300, core.privilege_mode),
                core.csr.read(0x304, core.privilege_mode),
                core.csr.read(0x344, core.privilege_mode),
            );
            break StopReason::PowerOff(code);
        }

        if verbose {
            log_cycle_state(cycle_count, &board);
        }

        board.tick();
        cycle_count += 1;
    };

    reason
}

fn log_cycle_state(cycle: u64, board: &Board) {
    let core = &board.soc.cpu.core0;
    println!(
        "[{:05} Cycle] IF_PC: 0x{:08X} | ID_PC: 0x{:08X} | EX_PC: 0x{:08X} | sp: 0x{:08X} | a0: {} | s0: {} | s5: {}",
        cycle,
        core.pc,
        core.if_id_reg.pc,
        core.id_ex_reg.pc,
        core.regs.read(2),
        core.regs.read(10),
        core.regs.read(8),
        core.regs.read(15),
    );
}
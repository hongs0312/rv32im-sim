use clap::Parser;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use rv32i_sim::RAM_SIZE;
use rv32i_sim::hardware::Board;
use rv32i_sim::{loader, logger, runner};

const OS_DIR: &str = "files/1000_os";
const OS_LINKER_SCRIPT: &str = "files/1000_os/kernel.ld";
const DISK_IMAGE_PATH: &str = "./files/1000_os/disk.tar";

#[derive(Parser, Debug)]
#[command(author, version, about = "RV32I C-Code Compiler & Pipelined Simulator")]
struct Args {
    #[arg(short, long, default_value = "files/build_baremetal.sh")]
    source: String,

    #[arg(long, default_value = "files/mini_sbi.s")]
    sbi_source: String,

    #[arg(long, default_value = "files/baremetal.bin")]
    bin_source: String,

    #[arg(short, long, default_value_t = false)]
    verbose: bool,

    /// 최대 실행 사이클 (0이면 무제한)
    #[arg(short, long, default_value_t = 100_000)]
    max_steps: u64,

    /// 초기 고속 실행(Fast-forward) 사이클 수
    #[arg(short, long, default_value_t = 0)]
    cycles: u64,

    #[arg(short, long, default_value_t = false)]
    tui: bool,

    /// 고속 실행을 중단할 목표 PC (16진수, 예: 0x80000000)
    #[arg(short, long, value_parser = parse_hex)]
    breakpoint: Option<u32>,

    #[arg(short, long, default_value_t = false)]
    os_mode: bool,

    /// ROI 성능 지표를 저장할 CSV 파일 경로
    #[arg(long)]
    csv: Option<PathBuf>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();

    // 1. 보드 생성 및 펌웨어/프로그램 로드
    let mut board = setup_board(&args)?;

    // 2. 브레이크포인트 또는 지정 사이클까지 고속 실행
    fast_forward(&mut board, &args);

    // 3. 실행 모드 분기
    if args.os_mode {
        runner::os_simulation(board, args.verbose, args.max_steps);
    } else if args.tui {
        logger::IS_TUI_MODE.store(true, Ordering::Relaxed);
        println!("[3/3] TUI 시뮬레이터 시작\n");
        rv32i_sim::tui::app::run_tui(board)?;
    } else {
        runner::pipeline_simulation(board, args.verbose, args.max_steps, args.csv.as_deref());
    }

    Ok(())
}

fn setup_board(args: &Args) -> Result<Board, Box<dyn std::error::Error>> {
    if !args.os_mode && !Path::new(&args.source).exists() {
        return Err(format!("'{}' 파일을 찾을 수 없습니다.", args.source).into());
    }

    let sbi_program = loader::compile_sbi(&args.sbi_source);
    let mut board = Board::new(RAM_SIZE, DISK_IMAGE_PATH);

    let payload = if args.os_mode {
        println!("[1/3] OS 및 펌웨어 로드 준비");
        loader::compile_and_extract_os(OS_DIR, OS_LINKER_SCRIPT)
    } else {
        println!("[1/3] 베어메탈 프로그램 로드 준비");
        loader::compile_and_extract(&args.source, &args.bin_source)
    };

    loader::setup_hardware_with_sbi(&mut board, &sbi_program, &payload);
    Ok(board)
}

fn fast_forward(board: &mut Board, args: &Args) {
    if let Some(target_pc) = args.breakpoint {
        println!("[2/3] 브레이크포인트(0x{target_pc:08X})까지 고속 실행 중...");
        while board.pc() != target_pc && !board.syscon.is_halted {
            board.tick();
        }
        if board.syscon.is_halted {
            println!("목표 PC 도달 전 프로그램 종료 (PC: 0x{:08X})", board.pc());
        } else {
            println!("목표 PC 0x{:08X} 도달 완료!", board.pc());
        }
    } else if args.cycles > 0 {
        println!("[2/3] {} 사이클 동안 고속 실행 중...", args.cycles);
        for _ in 0..args.cycles {
            if board.syscon.is_halted {
                println!("프로그램이 종료되었습니다. (PC: 0x{:08X})", board.pc());
                break;
            }
            board.tick();
        }
    } else {
        println!("[2/3] 브레이크포인트 미설정 (초기 상태에서 대기)");
    }
}

fn parse_hex(src: &str) -> Result<u32, std::num::ParseIntError> {
    let src = src
        .strip_prefix("0x")
        .or_else(|| src.strip_prefix("0X"))
        .unwrap_or(src);
    u32::from_str_radix(src, 16)
}

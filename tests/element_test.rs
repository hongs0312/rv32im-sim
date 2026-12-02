#[cfg(test)]
mod tests {
    use rv32i_sim::hardware::clocked::Clocked;
    use rv32i_sim::hardware::soc::cpu::core::alu::Alu;
    use rv32i_sim::hardware::soc::cpu::core::alu::types::{AluInputs, AluOperation, AluRequest};
    use rv32i_sim::hardware::soc::cpu::core::decoder::Decoder;
    use rv32i_sim::hardware::units::types::{DivOp, IntOp, MulOp, ShiftOp};

    /// evaluate/commit 루프를 돌려 (결과값, zero 플래그, 소요 사이클 수)를 반환
    fn run_alu_with_cycles(
        alu: &mut Alu,
        operation: AluOperation,
        a: u32,
        b: u32,
    ) -> (u32, bool, u8) {
        let mut request = Some(AluRequest { operation, a, b });
        let mut cycles = 0;

        loop {
            cycles += 1;
            let (out, next_state) = alu.evaluate(&AluInputs {
                request,
                result_ready: true,
                flush: false,
            });
            alu.commit(next_state);

            // 첫 사이클에 요청이 수락되면 이후 사이클에는 None 전달
            request = None;

            if let Some(res) = out.result {
                assert!(alu.is_idle(), "결과 수락 후 ALU는 Idle 상태여야 합니다.");
                return (res.value, res.zero, cycles);
            }
            assert!(
                cycles < 64,
                "ALU 연산이 종료되지 않고 무한 루프에 빠졌습니다."
            );
        }
    }

    /// 1사이클 연산 전용 축약 헬퍼
    fn run_alu(alu: &mut Alu, operation: AluOperation, a: u32, b: u32) -> (u32, bool) {
        let (val, zero, cycles) = run_alu_with_cycles(alu, operation, a, b);
        assert_eq!(
            cycles, 1,
            "단일 사이클 연산이 1사이클 만에 완료되지 않았습니다."
        );
        (val, zero)
    }

    #[test]
    fn alutest() {
        let mut alu = Alu::new();

        // 1. 산술 연산 (ADD / SUB)
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Add), 0x1000, 4),
            (0x1004, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Add), 10, 20),
            (30, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Add), 10, 0xFFFFFFFC),
            (6, false)
        );

        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Sub), 5, 5),
            (0, true)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Sub), 5, 3),
            (2, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Sub), 20, 10),
            (10, false)
        );

        // 2. 비교 연산 (SLT / SLTU)
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Slt), 0xFFFFFFFC, 10),
            (1, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Slt), 10, 0xFFFFFFFC),
            (0, true)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Slt), 5, 5),
            (0, true)
        );

        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Sltu), 10, 0xFFFFFFFC),
            (1, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Sltu), 0xFFFFFFFC, 10),
            (0, true)
        );

        // 3. 시프트 연산 (SLL / SRL / SRA)
        assert_eq!(
            run_alu(&mut alu, AluOperation::Shift(ShiftOp::Sll), 0b101, 2),
            (20, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Shift(ShiftOp::Sll), 1, 3),
            (8, false)
        );

        assert_eq!(
            run_alu(&mut alu, AluOperation::Shift(ShiftOp::Srl), 0b1000, 2),
            (2, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Shift(ShiftOp::Srl), 16, 2),
            (4, false)
        );

        assert_eq!(
            run_alu(&mut alu, AluOperation::Shift(ShiftOp::Sra), 0xFFFFFFFC, 1),
            (0xFFFFFFFE, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Shift(ShiftOp::Sra), 0xFFFFFFF0, 2),
            (0xFFFFFFFC, false)
        );

        // 4. 비트 논리 연산 (XOR / OR / AND)
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Xor), 0b1010, 0b1100),
            (0b0110, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Xor), 0b1010, 0b0101),
            (15, false)
        );

        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Or), 0b1010, 0b0101),
            (0b1111, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::Or), 10, 5),
            (15, false)
        );

        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::And), 0b1010, 0b1100),
            (0b1000, false)
        );
        assert_eq!(
            run_alu(&mut alu, AluOperation::Int(IntOp::And), 10, 12),
            (8, false)
        );
    }

    #[test]
    fn alu_multicycle_test() {
        let mut alu = Alu::new();

        // MUL: 3사이클 지연시간 검증
        assert_eq!(
            run_alu_with_cycles(&mut alu, AluOperation::Mul(MulOp::Mul), 6, 7),
            (42, false, 3)
        );

        // DIV: 20사이클 지연시간 및 0 나눗셈 스펙 검증
        assert_eq!(
            run_alu_with_cycles(&mut alu, AluOperation::Div(DivOp::Div), 100, 7),
            (14, false, 20)
        );
        assert_eq!(
            run_alu_with_cycles(&mut alu, AluOperation::Div(DivOp::Div), 100, 0),
            (u32::MAX, false, 20)
        );
    }

    #[test]
    fn imm_gen_test() {
        let inst_i = 0b000000000001_00000_000_00000_0010011; // ADDI x0, x0, 1
        assert_eq!(Decoder::imm_gen(inst_i), 1);

        let inst_s = 0b0000000_00001_00000_010_00000_0100011; // SW x1, 0(x0)
        assert_eq!(Decoder::imm_gen(inst_s), 0);

        let inst_b = 0b0000000_00001_00000_000_00000_1100011; // BEQ x0, x1, 0
        assert_eq!(Decoder::imm_gen(inst_b), 0);
    }

    #[test]
    fn register_file_test() {
        let mut regs = rv32i_sim::hardware::soc::cpu::core::register::RegisterFile::new();

        regs.write(1, 42);
        assert_eq!(regs.read(1), 42);

        assert_eq!(regs.read(0), 0);
        regs.write(0, 100);
        assert_eq!(regs.read(0), 0);
    }
}

#[cfg(test)]
mod tests {
    use rv32i_sim::hardware::clocked::Clocked;
    use rv32i_sim::hardware::soc::cpu::core::alu::types::{AluInputs, AluOperation, AluRequest};
    use rv32i_sim::hardware::soc::cpu::core::alu::Alu;
    use rv32i_sim::hardware::soc::cpu::core::decoder::Decoder;

    /// 디코딩 -> evaluate/commit 루프를 돌려 (결과값, zero 플래그, 소요 사이클 수)를 반환
    fn run_alu_with_cycles(
        alu: &mut Alu,
        a: u32,
        b: u32,
        alu_op: u8,
        funct3: u8,
        funct7: u8,
    ) -> (u32, bool, u8) {
        let operation =
            AluOperation::decode(alu_op, funct3, funct7).expect("유효하지 않은 ALU 제어 신호");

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
    fn run_alu(alu: &mut Alu, a: u32, b: u32, alu_op: u8, funct3: u8, funct7: u8) -> (u32, bool) {
        let (val, zero, cycles) = run_alu_with_cycles(alu, a, b, alu_op, funct3, funct7);
        assert_eq!(
            cycles, 1,
            "단일 사이클 연산이 1사이클 만에 완료되지 않았습니다."
        );
        (val, zero)
    }

    #[test]
    fn alutest() {
        let mut alu = Alu::new();

        // 1. Memory / Load-Store (alu_op = 0b000)
        assert_eq!(run_alu(&mut alu, 0x1000, 4, 0b000, 0, 0), (0x1004, false));

        // 2. Branch Instructions (alu_op = 0b001)
        assert_eq!(run_alu(&mut alu, 5, 5, 0b001, 0x0, 0), (0, true)); // BEQ
        assert_eq!(run_alu(&mut alu, 5, 3, 0b001, 0x0, 0), (2, false));
        assert_eq!(run_alu(&mut alu, 5, 3, 0b001, 0x1, 0), (2, false)); // BNE
        assert_eq!(run_alu(&mut alu, 5, 5, 0b001, 0x1, 0), (0, true));
        assert_eq!(run_alu(&mut alu, 0xFFFFFFFC, 10, 0b001, 0x4, 0), (1, false)); // BLT
        assert_eq!(run_alu(&mut alu, 10, 0xFFFFFFFC, 0b001, 0x4, 0), (0, true));
        assert_eq!(run_alu(&mut alu, 10, 0xFFFFFFFC, 0b001, 0x5, 0), (0, true)); // BGE
        assert_eq!(run_alu(&mut alu, 5, 5, 0b001, 0x5, 0), (0, true));
        assert_eq!(run_alu(&mut alu, 0xFFFFFFFC, 10, 0b001, 0x5, 0), (1, false));
        assert_eq!(run_alu(&mut alu, 10, 0xFFFFFFFC, 0b001, 0x6, 0), (1, false)); // BLTU
        assert_eq!(run_alu(&mut alu, 0xFFFFFFFC, 10, 0b001, 0x6, 0), (0, true));
        assert_eq!(run_alu(&mut alu, 0xFFFFFFFC, 10, 0b001, 0x7, 0), (0, true)); // BGEU
        assert_eq!(run_alu(&mut alu, 10, 0xFFFFFFFC, 0b001, 0x7, 0), (1, false));

        // 3. R-Type Instructions (alu_op = 0b010)
        assert_eq!(run_alu(&mut alu, 10, 20, 0b010, 0x0, 0x00), (30, false)); // ADD
        assert_eq!(run_alu(&mut alu, 20, 10, 0b010, 0x0, 0x20), (10, false)); // SUB
        assert_eq!(run_alu(&mut alu, 0b101, 2, 0b010, 0x1, 0x00), (20, false)); // SLL
        assert_eq!(
            run_alu(&mut alu, 0xFFFFFFFC, 10, 0b010, 0x2, 0x00),
            (1, false)
        ); // SLT
        assert_eq!(
            run_alu(&mut alu, 10, 0xFFFFFFFC, 0b010, 0x2, 0x00),
            (0, true)
        );
        assert_eq!(
            run_alu(&mut alu, 10, 0xFFFFFFFC, 0b010, 0x3, 0x00),
            (1, false)
        ); // SLTU
        assert_eq!(
            run_alu(&mut alu, 0b1010, 0b1100, 0b010, 0x4, 0x00),
            (0b0110, false)
        ); // XOR
        assert_eq!(run_alu(&mut alu, 0b1000, 2, 0b010, 0x5, 0x00), (2, false)); // SRL
        assert_eq!(
            run_alu(&mut alu, 0xFFFFFFFC, 1, 0b010, 0x5, 0x20),
            (0xFFFFFFFE, false)
        ); // SRA
        assert_eq!(
            run_alu(&mut alu, 0b1010, 0b0101, 0b010, 0x6, 0x00),
            (0b1111, false)
        ); // OR
        assert_eq!(
            run_alu(&mut alu, 0b1010, 0b1100, 0b010, 0x7, 0x00),
            (0b1000, false)
        ); // AND

        // 4. I-Type Instructions (alu_op = 0b011)
        assert_eq!(run_alu(&mut alu, 10, 5, 0b011, 0x0, 0), (15, false)); // ADDI
        assert_eq!(run_alu(&mut alu, 10, 0xFFFFFFFC, 0b011, 0x0, 0), (6, false));
        assert_eq!(run_alu(&mut alu, 1, 3, 0b011, 0x1, 0), (8, false)); // SLLI
        assert_eq!(run_alu(&mut alu, 0xFFFFFFFC, 10, 0b011, 0x2, 0), (1, false)); // SLTI
        assert_eq!(run_alu(&mut alu, 0xFFFFFFFC, 10, 0b011, 0x3, 0), (0, true)); // SLTIU
        assert_eq!(
            run_alu(&mut alu, 0b1010, 0b0101, 0b011, 0x4, 0),
            (15, false)
        ); // XORI
        assert_eq!(run_alu(&mut alu, 16, 2, 0b011, 0x5, 0), (4, false)); // SRLI
        assert_eq!(
            run_alu(&mut alu, 0xFFFFFFF0, 2, 0b011, 0x5, 0x20),
            (0xFFFFFFFC, false)
        ); // SRAI
        assert_eq!(run_alu(&mut alu, 10, 5, 0b011, 0x6, 0), (15, false)); // ORI
        assert_eq!(run_alu(&mut alu, 10, 12, 0b011, 0x7, 0), (8, false)); // ANDI
    }

    #[test]
    fn alu_multicycle_test() {
        let mut alu = Alu::new();

        // MUL: 3사이클 지연시간 검증
        assert_eq!(
            run_alu_with_cycles(&mut alu, 6, 7, 0b010, 0x0, 0x01),
            (42, false, 3)
        );

        // DIV: 20사이클 지연시간 및 0 나눗셈 스펙 검증
        assert_eq!(
            run_alu_with_cycles(&mut alu, 100, 7, 0b010, 0x4, 0x01),
            (14, false, 20)
        );
        assert_eq!(
            run_alu_with_cycles(&mut alu, 100, 0, 0b010, 0x4, 0x01),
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

        regs.write(1, 42, true);
        assert_eq!(regs.read(1), 42);

        assert_eq!(regs.read(0), 0);
        regs.write(0, 100, true);
        assert_eq!(regs.read(0), 0);
    }
}

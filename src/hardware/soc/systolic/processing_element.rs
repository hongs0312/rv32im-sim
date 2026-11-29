/*
    systolic array의 processing element를 구현한 모듈
    ProcessingElement는 A와 B 데이터를 입력받아 곱셈을 수행하고, 결과를 누적하여 psum에 저장합니다.
    또한, A와 B 데이터를 다음 PE로 전달하기 위해 a_reg과 b_reg에 저장합니다.
*/
use super::StreamValue;
use crate::hardware::clocked::Clocked;

pub const MAC_LATENCY: usize = 2; // 곱셈-누적 연산에 필요한 사이클 수 (파이프라인 구조로 인해 2사이클 소요)

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PeInputs {
    pub a_in: StreamValue,
    pub b_in: StreamValue,
    pub clear: bool,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PeOutputs {
    pub a_out: StreamValue,
    pub b_out: StreamValue,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct ProcessingElement {
    pub psum: i32, // OS 방식: PE 내부에 고정되어 누적되는 결과 (Accumulator)

    pub a_reg: StreamValue, // A 데이터 레지스터
    pub b_reg: StreamValue, // B 데이터 레지스터

    pub mul_reg: i32, // 곱셈 결과 레지스터 (곱셈 결과를 다음 PE로 전달하기 위해 사용)
    pub mul_valid: bool, // 곱셈 결과가 유효한지 여부

    pub is_active: bool, // 현재 사이클에서 PE가 활성화되어 연산을 수행하는지 여부
}

impl ProcessingElement {
    #[rustfmt::skip]
    pub const fn new() -> Self {
        Self {
            psum: 0,
            a_reg: StreamValue { value: 0, valid: false },
            b_reg: StreamValue { value: 0, valid: false },

            mul_reg: 0,
            mul_valid: false,

            is_active: false,
        }
    }

    /// 누적(k > 0) 시 psum은 유지하고 내부 파이프라인 레지스터만 초기화
    pub fn reset_pipeline(&mut self) {
        let psum = self.psum;
        *self = Self::new();
        self.psum = psum;
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }
}

impl Clocked for ProcessingElement {
    type Inputs = PeInputs;
    type Outputs = PeOutputs;
    type State = Self;

    fn evaluate(&self, inputs: &Self::Inputs) -> (Self::Outputs, Self::State) {
        if inputs.clear {
            return (PeOutputs::default(), Self::new());
        }

        // 현재 레지스터 값을 이웃 PE로 내보내는 출력 포트
        let outputs = PeOutputs {
            a_out: self.a_reg,
            b_out: self.b_reg,
        };

        let prev_mul_valid = self.mul_valid;
        let next_psum = match prev_mul_valid {
            true => self.psum.wrapping_add(self.mul_reg),
            false => self.psum,
        };

        // 현재 입력 A와 B를 곱셈하여 mul_reg에 저장
        let current_input_valid = inputs.a_in.valid && inputs.b_in.valid;
        let next_mul_reg = match current_input_valid {
            true => (inputs.a_in.value as i32).wrapping_mul(inputs.b_in.value as i32),
            false => self.mul_reg,
        };

        // 다음 상태를 계산하여 새로운 ProcessingElement 상태를 생성
        let next_state = Self {
            psum: next_psum,
            a_reg: inputs.a_in,
            b_reg: inputs.b_in,
            mul_reg: next_mul_reg,
            mul_valid: current_input_valid,
            is_active: current_input_valid || prev_mul_valid,
        };

        (outputs, next_state)
    }

    fn commit(&mut self, next: Self::State) {
        *self = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid(value: u32) -> StreamValue {
        StreamValue { value, valid: true }
    }

    fn invalid() -> StreamValue {
        StreamValue {
            value: 0,
            valid: false,
        }
    }

    fn tick(pe: &mut ProcessingElement, a_in: StreamValue, b_in: StreamValue) -> PeOutputs {
        let (out, next) = pe.evaluate(&PeInputs {
            a_in,
            b_in,
            clear: false,
        });
        pe.commit(next);
        out
    }

    #[test]
    fn pe_accumulates_product() {
        let mut pe = ProcessingElement::new();

        // Cycle 1: A=2, B=3 입력 -> 곱셈 결과 6을 mul_reg에 래치, psum은 아직 0
        let out1 = tick(&mut pe, valid(2), valid(3));
        assert_eq!(out1.a_out, invalid());
        assert_eq!(out1.b_out, invalid());
        assert_eq!(pe.psum, 0);
        assert!(pe.is_active);

        // Cycle 2: A=4, B=5 입력 -> 이전 곱셈 결과 6을 psum에 누적, 이전 입력 (2, 3) 출력
        let out2 = tick(&mut pe, valid(4), valid(5));
        assert_eq!(out2.a_out, valid(2));
        assert_eq!(out2.b_out, valid(3));
        assert_eq!(pe.psum, 6);
        assert!(pe.is_active);

        // Cycle 3: 무효 입력 -> 이전 곱셈 결과 20을 psum에 누적(합계 26), 이전 입력 (4, 5) 출력
        let out3 = tick(&mut pe, invalid(), invalid());
        assert_eq!(out3.a_out, valid(4));
        assert_eq!(out3.b_out, valid(5));
        assert_eq!(pe.psum, 26);
        assert!(pe.is_active);

        // Cycle 4: 무효 입력 -> 누적할 곱셈 결과가 없으므로 psum 유지, 비활성화
        let out4 = tick(&mut pe, invalid(), invalid());
        assert_eq!(out4.a_out, invalid());
        assert_eq!(out4.b_out, invalid());
        assert_eq!(pe.psum, 26);
        assert!(!pe.is_active);
    }

    #[test]
    fn pe_clear_resets_state() {
        let mut pe = ProcessingElement::new();

        // 연산 진행 중 상태 만들기
        tick(&mut pe, valid(3), valid(4));
        tick(&mut pe, valid(5), valid(6));
        assert_eq!(pe.psum, 12);

        // clear 신호 인가 -> 출력과 다음 상태 모두 초기화
        let (out, next) = pe.evaluate(&PeInputs {
            a_in: valid(9),
            b_in: valid(9),
            clear: true,
        });
        assert_eq!(out, PeOutputs::default());

        pe.commit(next);
        assert_eq!(pe, ProcessingElement::new());
    }
}

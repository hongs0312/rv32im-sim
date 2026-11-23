use crate::hardware::clocked::{Clocked, CycleState};
use crate::hardware::units::types::{IntOp, UnitInputs, UnitOutputs, UnitRequest, UnitState};

pub struct IntegerUnit {
    latency: u8,
    state: UnitState<IntOp>,
}

impl IntegerUnit {
    pub fn new(latency: u8) -> Self {
        assert!(latency >= 1, "정수 유닛 지연시간은 1 이상이어야 합니다.");

        Self {
            latency,
            state: UnitState::Idle,
        }
    }

    pub fn state(&self) -> UnitState<IntOp> {
        self.state
    }

    fn calculate_result(request: UnitRequest<IntOp>) -> u32 {
        let UnitRequest { operation, a, b } = request;

        match operation {
            IntOp::Add => a.wrapping_add(b),
            IntOp::Sub => a.wrapping_sub(b),

            IntOp::And => a & b,
            IntOp::Or => a | b,
            IntOp::Xor => a ^ b,

            IntOp::Slt => u32::from((a as i32) < (b as i32)),
            IntOp::Sltu => u32::from(a < b),

            IntOp::PassB => b, // Lui

                               // _ => unreachable!("정수 유닛에 잘못된 연산이 전달되었습니다."),
        }
    }

    fn finish(
        result: u32,
        result_ready: bool,
        request_ready: bool,
    ) -> (UnitOutputs, UnitState<IntOp>) {
        let next = if result_ready {
            UnitState::Idle
        } else {
            UnitState::ResultReady { result }
        };

        (
            UnitOutputs {
                request_ready,
                result: Some(result),
            },
            next,
        )
    }
}

impl Clocked for IntegerUnit {
    type Inputs = UnitInputs<IntOp>;
    type Outputs = UnitOutputs;
    type State = UnitState<IntOp>;

    fn evaluate(&self, inputs: &Self::Inputs) -> (Self::Outputs, Self::State) {
        if inputs.flush {
            return (UnitOutputs::default(), UnitState::Idle);
        }

        let mut working_state = match self.state {
            UnitState::Idle => {
                // 요청이 없으면 Idle 상태를 유지
                let Some(request) = inputs.request else {
                    return (
                        UnitOutputs {
                            request_ready: true,
                            result: None,
                        },
                        UnitState::Idle,
                    );
                };

                // 정수 연산 요청인지 확인
                // assert_eq!(request.operation.unit(), UnitKind::Integer);

                UnitState::Running {
                    cycles_left: self.latency,
                    request,
                }
            }
            _ => self.state,
        };

        // 틱 진행 후 아직 대기해야 하면(> 0) true, 완료 시점(== 0)이면 false 반환
        if working_state.tick_wait() {
            return (
                UnitOutputs {
                    request_ready: false,
                    result: None,
                },
                working_state,
            );
        }

        match working_state {
            UnitState::Running { request, .. } => {
                let result = Self::calculate_result(request);
                Self::finish(result, inputs.result_ready, true)
            }
            UnitState::ResultReady { result } => Self::finish(result, inputs.result_ready, true),
            UnitState::Idle => unreachable!("Idle 상태에서 tick_wait()가 false를 반환했습니다."),
        }
    }

    fn commit(&mut self, next: Self::State) {
        self.state = next;
    }
}

use crate::hardware::clocked::{Clocked, CycleState};
use crate::hardware::units::types::{MulOp, UnitInputs, UnitOutputs, UnitRequest, UnitState};

pub struct MultiplierUnit {
    latency: u8,
    state: UnitState<MulOp>,
}

impl MultiplierUnit {
    pub fn new(latency: u8) -> Self {
        assert!(latency >= 1, "곱셈기 지연시간은 1 이상이어야 합니다.");

        Self {
            latency,
            state: UnitState::Idle,
        }
    }

    pub fn state(&self) -> UnitState<MulOp> {
        self.state
    }

    fn calculate_result(request: UnitRequest<MulOp>) -> u32 {
        let UnitRequest { operation, a, b } = request;

        match operation {
            MulOp::Mul => a.wrapping_mul(b),

            MulOp::Mulh => {
                let lhs = a as i32 as i64;
                let rhs = b as i32 as i64;

                ((lhs * rhs) >> 32) as u32
            }

            MulOp::Mulhsu => {
                let lhs = a as i32 as i64;
                let rhs = b as i64;

                ((lhs * rhs) >> 32) as u32
            }

            MulOp::Mulhu => {
                let lhs = a as u64;
                let rhs = b as u64;

                ((lhs * rhs) >> 32) as u32
            } // _ => unreachable!("곱셈기에 잘못된 연산이 전달되었습니다."),
        }
    }

    fn finish(
        result: u32,
        result_ready: bool,
        request_ready: bool,
    ) -> (UnitOutputs, UnitState<MulOp>) {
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

impl Clocked for MultiplierUnit {
    type Inputs = UnitInputs<MulOp>;
    type Outputs = UnitOutputs;
    type State = UnitState<MulOp>;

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

                // 곱셈 연산 요청인지 확인
                // assert_eq!(request.operation.unit(), UnitKind::Multiply);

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
            UnitState::Idle => {
                unreachable!("Idle 상태에서 tick_wait()가 false를 반환했습니다.")
            }
        }
    }

    fn commit(&mut self, next: Self::State) {
        self.state = next;
    }
}

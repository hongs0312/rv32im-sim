use crate::hardware::clocked::{Clocked, CycleState};
use crate::hardware::units::types::{DivOp, UnitInputs, UnitOutputs, UnitRequest, UnitState};

pub struct DividerUnit {
    latency: u8,
    state: UnitState<DivOp>,
}

impl DividerUnit {
    pub fn new(latency: u8) -> Self {
        assert!(latency >= 1, "나눗셈기 지연시간은 1 이상이어야 합니다.");

        Self {
            latency,
            state: UnitState::Idle,
        }
    }

    pub fn state(&self) -> UnitState<DivOp> {
        self.state
    }

    fn calculate_signed(a: u32, b: u32) -> (u32, u32) {
        let dividend = a as i32;
        let divisor = b as i32;

        // 이 두 경우는 트랩이 아니라 정의된 결과값을 반환한다.
        if divisor == 0 {
            (u32::MAX, a)
        } else if dividend == i32::MIN && divisor == -1 {
            (i32::MIN as u32, 0)
        } else {
            ((dividend / divisor) as u32, (dividend % divisor) as u32)
        }
    }

    fn calculate_unsigned(a: u32, b: u32) -> (u32, u32) {
        if b == 0 {
            (u32::MAX, a)
        } else {
            (a / b, a % b)
        }
    }

    fn calculate_result(request: UnitRequest<DivOp>) -> u32 {
        let UnitRequest { operation, a, b } = request;

        match operation {
            DivOp::Div => Self::calculate_signed(a, b).0,
            DivOp::Rem => Self::calculate_signed(a, b).1,
            DivOp::Divu => Self::calculate_unsigned(a, b).0,
            DivOp::Remu => Self::calculate_unsigned(a, b).1,
        }
    }

    fn finish(
        result: u32,
        result_ready: bool,
        request_ready: bool,
    ) -> (UnitOutputs, UnitState<DivOp>) {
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

impl Clocked for DividerUnit {
    type Inputs = UnitInputs<DivOp>;
    type Outputs = UnitOutputs;
    type State = UnitState<DivOp>;

    fn evaluate(&self, inputs: &Self::Inputs) -> (Self::Outputs, Self::State) {
        if inputs.flush {
            return (UnitOutputs::default(), UnitState::Idle);
        }

        let mut working_state = match self.state {
            UnitState::Idle => {
                let Some(request) = inputs.request else {
                    return (
                        UnitOutputs {
                            request_ready: true,
                            result: None,
                        },
                        UnitState::Idle,
                    );
                };

                UnitState::Running {
                    cycles_left: self.latency,
                    request,
                }
            }
            _ => self.state,
        };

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
                // Idle에서 latency=1 요청을 바로 수락한 경우에만 request_ready = true
                Self::finish(result, inputs.result_ready, self.state.is_idle())
            }
            UnitState::ResultReady { result } => {
                // 이전 결과를 들고 대기 중이므로 새 요청은 수락 불가 (request_ready = false)
                Self::finish(result, inputs.result_ready, false)
            }
            UnitState::Idle => unreachable!("Idle 상태에서 tick_wait()가 false를 반환했습니다."),
        }
    }

    fn commit(&mut self, next: Self::State) {
        self.state = next;
    }
}

use crate::hardware::clocked::{Clocked, CycleState};
use crate::hardware::units::types::{ShiftOp, UnitInputs, UnitOutputs, UnitRequest, UnitState};

pub struct ShifterUnit {
    latency: u8,
    state: UnitState<ShiftOp>,
}

impl ShifterUnit {
    pub fn new(latency: u8) -> Self {
        assert!(latency >= 1, "쉬프터 지연시간은 1 이상이어야 합니다.");

        Self {
            latency,
            state: UnitState::Idle,
        }
    }

    pub fn state(&self) -> UnitState<ShiftOp> {
        self.state
    }

    fn calculate_result(request: UnitRequest<ShiftOp>) -> u32 {
        let UnitRequest { operation, a, b } = request;
        let shamt = b & 0x1F;

        match operation {
            ShiftOp::Sll => a << shamt,
            ShiftOp::Srl => a >> shamt,
            ShiftOp::Sra => ((a as i32) >> shamt) as u32,
        }
    }

    fn finish(
        result: u32,
        result_ready: bool,
        request_ready: bool,
    ) -> (UnitOutputs, UnitState<ShiftOp>) {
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

impl Clocked for ShifterUnit {
    type Inputs = UnitInputs<ShiftOp>;
    type Outputs = UnitOutputs;
    type State = UnitState<ShiftOp>;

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

                // assert_eq!(request.operation.unit(), UnitKind::Shift);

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

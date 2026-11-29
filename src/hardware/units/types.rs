use crate::hardware::clocked::CycleState;

// 유닛 연산 종류
#[rustfmt::skip]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntOp {
    Add, Sub, 
    And, Or, Xor,
    Slt, Sltu, PassB,
}

#[rustfmt::skip]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShiftOp {
    Sll, Srl, Sra,
}

#[rustfmt::skip]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MulOp {
    Mul, Mulh,
    Mulhsu, Mulhu,
}

#[rustfmt::skip]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DivOp {
    Div, Divu,
    Rem, Remu,
}

// 유닛 요청 구조체
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitRequest<Op> {
    pub operation: Op,
    pub a: u32,
    pub b: u32,
}

// 유닛 입력 구조체
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitInputs<Op> {
    pub request: Option<UnitRequest<Op>>,
    pub result_ready: bool,
    pub flush: bool,
}

impl<Op> Default for UnitInputs<Op> {
    fn default() -> Self {
        Self {
            request: None,
            result_ready: false,
            flush: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitOutputs<Res = u32> {
    pub request_ready: bool,
    pub result: Option<Res>,
}

impl<Res> Default for UnitOutputs<Res> {
    fn default() -> Self {
        Self {
            request_ready: false,
            result: None,
        }
    }
}

impl<Res> UnitOutputs<Res> {
    pub fn request_fire<Op>(&self, inputs: &UnitInputs<Op>) -> bool {
        !inputs.flush && self.request_ready && inputs.request.is_some()
    }

    pub fn result_fire<Op>(&self, inputs: &UnitInputs<Op>) -> bool {
        !inputs.flush && inputs.result_ready && self.result.is_some()
    }

    pub fn map_result<T>(self, f: impl FnOnce(Res) -> T) -> UnitOutputs<T> {
        UnitOutputs {
            request_ready: self.request_ready,
            result: self.result.map(f),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitState<Op, Res = u32> {
    Idle,
    Running {
        cycles_left: u8,
        request: UnitRequest<Op>,
    },
    ResultReady {
        result: Res,
    },
}

impl<Op, Res> UnitState<Op, Res> {
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn map_op<NewOp>(self, f: impl FnOnce(Op) -> NewOp) -> UnitState<NewOp, Res> {
        match self {
            Self::Idle => UnitState::Idle,
            Self::Running {
                cycles_left,
                request,
            } => UnitState::Running {
                cycles_left,
                request: UnitRequest {
                    operation: f(request.operation),
                    a: request.a,
                    b: request.b,
                },
            },
            Self::ResultReady { result } => UnitState::ResultReady { result },
        }
    }
}

impl<Op, Res> Default for UnitState<Op, Res> {
    fn default() -> Self {
        Self::Idle
    }
}

// CycleState 트레이트 구현
impl<Op, Res> CycleState for UnitState<Op, Res> {
    fn cycles_left_mut(&mut self) -> Option<&mut u8> {
        match self {
            Self::Running { cycles_left, .. } => Some(cycles_left),
            _ => None,
        }
    }
}

/*
    alu.rs
    - 이 파일은 CPU의 산술 논리 연산 장치(ALU)를 정의합니다.
    - ALU는 두 개의 32비트 입력(a, b)과 ALU 제어 신호를 받아서 연산을 수행하고 결과를 반환합니다.
    - ALU 제어 신호는 opcode, funct3, funct7 필드에 따라 결정되며, 다양한 산술 및 논리 연산을 지원합니다.
    - Branch 명령어의 경우, ALU는 비교 연산을 수행하여 조건 분기 여부를 결정합니다.
*/
pub mod decode;

use crate::hardware::clocked::Clocked;
use crate::hardware::units::divider::DividerUnit;
use crate::hardware::units::integer::IntegerUnit;
use crate::hardware::units::multiplier::MultiplierUnit;
use crate::hardware::units::shifter::ShifterUnit;
use crate::hardware::units::types::{
    DivOp, IntOp, MulOp, ShiftOp, UnitInputs, UnitOutputs, UnitRequest, UnitState,
};

pub type AluRequest = UnitRequest<AluOperation>;
pub type AluInputs = UnitInputs<AluOperation>;
pub type AluOutputs = UnitOutputs<AluResult>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AluResult {
    pub value: u32,
    pub zero: bool,
}

impl AluResult {
    pub const fn new(value: u32) -> Self {
        Self {
            value,
            zero: value == 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitKind {
    Integer,
    Multiply,
    Divide,
    Shift,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AluOperation {
    Int(IntOp),
    Shift(ShiftOp),
    Mul(MulOp),
    Div(DivOp),
}

impl AluOperation {
    const fn unit(self) -> UnitKind {
        match self {
            Self::Int(_) => UnitKind::Integer,
            Self::Shift(_) => UnitKind::Shift,
            Self::Mul(_) => UnitKind::Multiply,
            Self::Div(_) => UnitKind::Divide,
        }
    }

    const fn as_int(self) -> Option<IntOp> {
        match self {
            Self::Int(op) => Some(op),
            _ => None,
        }
    }
    const fn as_mul(self) -> Option<MulOp> {
        match self {
            Self::Mul(op) => Some(op),
            _ => None,
        }
    }
    const fn as_div(self) -> Option<DivOp> {
        match self {
            Self::Div(op) => Some(op),
            _ => None,
        }
    }
    const fn as_shift(self) -> Option<ShiftOp> {
        match self {
            Self::Shift(op) => Some(op),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AluConfig {
    pub integer_cycles: u8,
    pub multiply_cycles: u8,
    pub divide_cycles: u8,
    pub shift_cycles: u8,
}

impl Default for AluConfig {
    fn default() -> Self {
        Self {
            integer_cycles: 1,
            multiply_cycles: 3,
            divide_cycles: 20,
            shift_cycles: 1,
        }
    }
}

pub struct Alu {
    integer: IntegerUnit,
    multiplier: MultiplierUnit,
    divider: DividerUnit,
    shifter: ShifterUnit,
    active_unit: Option<UnitKind>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AluState {
    integer: UnitState<IntOp>,
    multiplier: UnitState<MulOp>,
    divider: UnitState<DivOp>,
    shifter: UnitState<ShiftOp>,
    active_unit: Option<UnitKind>,
}

impl Alu {
    pub fn new() -> Self {
        Self::with_config(AluConfig::default())
    }

    pub fn with_config(config: AluConfig) -> Self {
        Self {
            integer: IntegerUnit::new(config.integer_cycles),
            multiplier: MultiplierUnit::new(config.multiply_cycles),
            divider: DividerUnit::new(config.divide_cycles),
            shifter: ShifterUnit::new(config.shift_cycles),
            active_unit: None,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.active_unit.is_none()
    }

    /// 순서: Integer, Multiply, Divide, Shift.
    pub fn states(&self) -> [UnitState<AluOperation>; 4] {
        [
            self.integer.state().map_op(AluOperation::Int),
            self.multiplier.state().map_op(AluOperation::Mul),
            self.divider.state().map_op(AluOperation::Div),
            self.shifter.state().map_op(AluOperation::Shift),
        ]
    }
}

impl Clocked for Alu {
    type Inputs = AluInputs;
    type Outputs = AluOutputs;
    type State = AluState;

    fn evaluate(&self, inputs: &Self::Inputs) -> (Self::Outputs, Self::State) {
        // 1. 플러시: 모든 유닛을 즉시 Idle로 초기화
        if inputs.flush {
            return (AluOutputs::default(), AluState::default());
        }

        // 2. 실행할 유닛 결정 (이미 돌고 있는 유닛 우선, 없으면 새 요청의 유닛)
        let request = match self.active_unit.is_none() {
            true => inputs.request,
            false => None,
        };

        let Some(selected) = self
            .active_unit
            .or_else(|| request.map(|req| req.operation.unit()))
        else {
            // 활성 유닛도 없고 요청도 없으면 그대로 Idle 유지
            return (
                AluOutputs {
                    request_ready: true,
                    result: None,
                },
                AluState::default(),
            );
        };

        // 3. 선택된 1개 유닛만 평가 (나머지 3개는 이미 Idle이므로 기본값 유지)
        let mut next_state = AluState::default();
        let (raw_out, next_idle) = match selected {
            UnitKind::Integer => eval_selected(
                &self.integer,
                &mut next_state.integer,
                request,
                inputs.result_ready,
                AluOperation::as_int,
            ),
            UnitKind::Multiply => eval_selected(
                &self.multiplier,
                &mut next_state.multiplier,
                request,
                inputs.result_ready,
                AluOperation::as_mul,
            ),
            UnitKind::Divide => eval_selected(
                &self.divider,
                &mut next_state.divider,
                request,
                inputs.result_ready,
                AluOperation::as_div,
            ),
            UnitKind::Shift => eval_selected(
                &self.shifter,
                &mut next_state.shifter,
                request,
                inputs.result_ready,
                AluOperation::as_shift,
            ),
        };

        // 4. 출력 조립 및 다음 활성 유닛 기록
        let mut output = raw_out.map_result(AluResult::new);
        output.request_ready &= self.active_unit.is_none();

        if !next_idle {
            next_state.active_unit = Some(selected);
        }

        (output, next_state)
    }

    fn commit(&mut self, next: Self::State) {
        self.integer.commit(next.integer);
        self.multiplier.commit(next.multiplier);
        self.divider.commit(next.divider);
        self.shifter.commit(next.shifter);
        self.active_unit = next.active_unit;
    }
}

impl Default for Alu {
    fn default() -> Self {
        Self::new()
    }
}

// ALU의 4개 유닛 중 하나를 선택하여 평가하고, 다음 상태를 업데이트하는 헬퍼 함수
fn eval_selected<U, Op>(
    unit: &U,
    next_slot: &mut UnitState<Op>,
    request: Option<AluRequest>,
    result_ready: bool,
    extract: fn(AluOperation) -> Option<Op>,
) -> (UnitOutputs, bool)
where
    U: Clocked<Inputs = UnitInputs<Op>, Outputs = UnitOutputs, State = UnitState<Op>>,
{
    let unit_req = request.and_then(|req| {
        extract(req.operation).map(|operation| UnitRequest {
            operation,
            a: req.a,
            b: req.b,
        })
    });

    let (out, next) = unit.evaluate(&UnitInputs {
        request: unit_req,
        result_ready,
        flush: false,
    });

    let is_idle = next.is_idle();
    *next_slot = next;
    (out, is_idle)
}

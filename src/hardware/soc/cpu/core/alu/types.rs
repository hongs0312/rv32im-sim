use crate::hardware::units::types::{
    DivOp, IntOp, MulOp, ShiftOp, UnitInputs, UnitOutputs, UnitRequest,
};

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
pub enum UnitKind {
    Integer,
    Multiply,
    Divide,
    Shift,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AluOperation {
    Int(IntOp),
    Shift(ShiftOp),
    Mul(MulOp),
    Div(DivOp),
}

impl AluOperation {
    pub const fn unit(self) -> UnitKind {
        match self {
            Self::Int(_) => UnitKind::Integer,
            Self::Shift(_) => UnitKind::Shift,
            Self::Mul(_) => UnitKind::Multiply,
            Self::Div(_) => UnitKind::Divide,
        }
    }

    pub const fn as_int(self) -> Option<IntOp> {
        match self {
            Self::Int(op) => Some(op),
            _ => None,
        }
    }
    pub const fn as_mul(self) -> Option<MulOp> {
        match self {
            Self::Mul(op) => Some(op),
            _ => None,
        }
    }
    pub const fn as_div(self) -> Option<DivOp> {
        match self {
            Self::Div(op) => Some(op),
            _ => None,
        }
    }
    pub const fn as_shift(self) -> Option<ShiftOp> {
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

pub type AluRequest = UnitRequest<AluOperation>;
pub type AluInputs = UnitInputs<AluOperation>;
pub type AluOutputs = UnitOutputs<AluResult>;

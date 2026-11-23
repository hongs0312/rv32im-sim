use crate::hardware::units::types::{
    DivOp, IntOp, MulOp, ShiftOp, UnitInputs, UnitOutputs, UnitRequest,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AluOperation {
    Int(IntOp),
    Shift(ShiftOp),
    Mul(MulOp),
    Div(DivOp),
}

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

pub type AluRequest = UnitRequest<AluOperation>;
pub type AluInputs = UnitInputs<AluOperation>;
pub type AluOutputs = UnitOutputs<AluResult>;
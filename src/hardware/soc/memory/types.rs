use crate::hardware::clocked::CycleState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BankRequest {
    pub row: usize,
    pub offset: usize,
    pub is_write: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankState {
    Idle,
    Precharging { cycles_left: u8, req: BankRequest }, // tRP
    Activating { cycles_left: u8, req: BankRequest },  // tRCD
    Accessing { cycles_left: u8, req: BankRequest },   // tCAS
}

impl CycleState for BankState {
    fn cycles_left_mut(&mut self) -> Option<&mut u8> {
        match self {
            BankState::Idle => None,
            BankState::Precharging { cycles_left, .. }
            | BankState::Activating { cycles_left, .. }
            | BankState::Accessing { cycles_left, .. } => Some(cycles_left),
        }
    }
}

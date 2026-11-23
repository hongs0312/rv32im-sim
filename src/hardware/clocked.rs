pub trait CycleState {
    fn cycles_left_mut(&mut self) -> Option<&mut u8>;

    /// 사이클을 1 감소시키고, 아직 대기해야 하면(> 0) true, 완료 시점(== 0)이면 false 반환
    fn tick_wait(&mut self) -> bool {
        if let Some(cycles) = self.cycles_left_mut() {
            *cycles = cycles.saturating_sub(1);

            // 아직 대기해야 하면 true, 완료 시점이면 false 반환
            return *cycles > 0;
        }
        false
    }
}

pub trait Clocked {
    type Inputs;
    type Outputs;
    type State;

    /// 현재 상태를 변경하지 않고 다음 상태를 계산한다.
    fn evaluate(&self, inputs: &Self::Inputs) -> (Self::Outputs, Self::State);

    /// 이미 계산한 다음 상태만 반영한다.
    fn commit(&mut self, next: Self::State);
}

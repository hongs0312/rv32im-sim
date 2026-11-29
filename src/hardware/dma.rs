use crate::hardware::clocked::Clocked;

pub const DMA_BLOCK_BYTES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaCommand {
    Read {
        base_addr: u32,
        block_count: usize,
        row_blocks: usize,
        stride_bytes: usize,
    },
    Write {
        base_addr: u32,
        block_count: usize,
        row_blocks: usize,
        stride_bytes: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaTransfer {
    pub base_addr: u32,
    pub block_count: usize,
    pub row_blocks: usize,
    pub stride_bytes: usize,
    pub issue_idx: usize,
    pub collect_idx: usize,
}

impl DmaTransfer {
    const fn new(
        base_addr: u32,
        block_count: usize,
        row_blocks: usize,
        stride_bytes: usize,
    ) -> Self {
        Self {
            base_addr,
            block_count,
            row_blocks: if row_blocks == 0 {
                block_count
            } else {
                row_blocks
            },
            stride_bytes,
            issue_idx: 0,
            collect_idx: 0,
        }
    }

    const fn block_addr(&self, idx: usize) -> u32 {
        if self.stride_bytes == 0 || self.row_blocks == 0 {
            self.base_addr + (idx * DMA_BLOCK_BYTES) as u32
        } else {
            let row = idx / self.row_blocks;
            let col = idx % self.row_blocks;
            self.base_addr + (row * self.stride_bytes + col * DMA_BLOCK_BYTES) as u32
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum DmaState {
    #[default]
    Idle,
    Reading(DmaTransfer),
    Writing(DmaTransfer),
    Done,
}

/// 이번 사이클에 버스로 발사(Issue)해야 할 요청
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaIssue {
    Read { addr: u32 },
    Write { addr: u32, block_idx: usize },
}

/// 이번 사이클에 버스에서 수거(Collect)해야 할 응답 대상
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaCollect {
    Read { addr: u32, block_idx: usize },
    Write { addr: u32 },
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct DmaInputs {
    pub start: Option<DmaCommand>,
    pub issue_accepted: bool,
    pub collect_data: Option<[u8; DMA_BLOCK_BYTES]>,
    pub collect_write_ack: bool,
    pub flush: bool,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct DmaOutputs {
    pub completed_read: Option<(usize, [u8; DMA_BLOCK_BYTES])>,
    pub done: bool,
}

pub struct BlockDma {
    state: DmaState,
}

impl BlockDma {
    pub const fn new() -> Self {
        Self {
            state: DmaState::Idle,
        }
    }

    pub const fn state(&self) -> DmaState {
        self.state
    }

    pub const fn is_idle(&self) -> bool {
        matches!(self.state, DmaState::Idle)
    }

    pub const fn is_done(&self) -> bool {
        matches!(self.state, DmaState::Done)
    }

    pub const fn is_ready_for_start(&self) -> bool {
        matches!(self.state, DmaState::Idle | DmaState::Done)
    }

    /// 현재 클럭에서 버스로 발사할 요청 조회 (부수 효과 없음)
    pub const fn issue_req(&self) -> Option<DmaIssue> {
        match self.state {
            DmaState::Reading(t) if t.issue_idx < t.block_count => Some(DmaIssue::Read {
                addr: t.block_addr(t.issue_idx),
            }),
            DmaState::Writing(t) if t.issue_idx < t.block_count => Some(DmaIssue::Write {
                addr: t.block_addr(t.issue_idx),
                block_idx: t.issue_idx,
            }),
            _ => None,
        }
    }

    /// 현재 클럭에서 버스로부터 수거할 응답 대상 조회 (부수 효과 없음)
    pub const fn collect_req(&self) -> Option<DmaCollect> {
        match self.state {
            DmaState::Reading(t) if t.collect_idx < t.block_count => Some(DmaCollect::Read {
                addr: t.block_addr(t.collect_idx),
                block_idx: t.collect_idx,
            }),
            DmaState::Writing(t) if t.collect_idx < t.block_count => Some(DmaCollect::Write {
                addr: t.block_addr(t.collect_idx),
            }),
            _ => None,
        }
    }
}

impl Clocked for BlockDma {
    type Inputs = DmaInputs;
    type Outputs = DmaOutputs;
    type State = DmaState;

    fn evaluate(&self, inputs: &Self::Inputs) -> (Self::Outputs, Self::State) {
        if inputs.flush {
            return (DmaOutputs::default(), DmaState::Idle);
        }

        match self.state {
            DmaState::Idle | DmaState::Done => {
                if let Some(cmd) = inputs.start {
                    let next = match cmd {
                        DmaCommand::Read {
                            base_addr,
                            block_count,
                            row_blocks,
                            stride_bytes,
                        } => {
                            if block_count == 0 {
                                DmaState::Done
                            } else {
                                DmaState::Reading(DmaTransfer::new(
                                    base_addr,
                                    block_count,
                                    row_blocks,
                                    stride_bytes,
                                ))
                            }
                        }
                        DmaCommand::Write {
                            base_addr,
                            block_count,
                            row_blocks,
                            stride_bytes,
                        } => {
                            if block_count == 0 {
                                DmaState::Done
                            } else {
                                DmaState::Writing(DmaTransfer::new(
                                    base_addr,
                                    block_count,
                                    row_blocks,
                                    stride_bytes,
                                ))
                            }
                        }
                    };
                    let done = matches!(next, DmaState::Done);
                    (
                        DmaOutputs {
                            completed_read: None,
                            done,
                        },
                        next,
                    )
                } else {
                    (
                        DmaOutputs {
                            completed_read: None,
                            done: self.is_done(),
                        },
                        self.state,
                    )
                }
            }

            DmaState::Reading(mut t) => {
                let completed_read = if t.collect_idx < t.block_count {
                    inputs.collect_data.map(|data| {
                        let idx = t.collect_idx;
                        t.collect_idx += 1;
                        (idx, data)
                    })
                } else {
                    None
                };

                if t.issue_idx < t.block_count && inputs.issue_accepted {
                    t.issue_idx += 1;
                }

                let next = if t.collect_idx >= t.block_count {
                    DmaState::Done
                } else {
                    DmaState::Reading(t)
                };

                (
                    DmaOutputs {
                        completed_read,
                        done: matches!(next, DmaState::Done),
                    },
                    next,
                )
            }

            DmaState::Writing(mut t) => {
                if t.collect_idx < t.block_count && inputs.collect_write_ack {
                    t.collect_idx += 1;
                }

                if t.issue_idx < t.block_count && inputs.issue_accepted {
                    t.issue_idx += 1;
                }

                let next = if t.collect_idx >= t.block_count {
                    DmaState::Done
                } else {
                    DmaState::Writing(t)
                };

                (
                    DmaOutputs {
                        completed_read: None,
                        done: matches!(next, DmaState::Done),
                    },
                    next,
                )
            }
        }
    }

    fn commit(&mut self, next: Self::State) {
        self.state = next;
    }
}

impl Default for BlockDma {
    fn default() -> Self {
        Self::new()
    }
}

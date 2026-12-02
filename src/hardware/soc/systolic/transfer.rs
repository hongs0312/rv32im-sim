use crate::hardware::clocked::Clocked;
use crate::hardware::dma::{DmaCollect, DmaCommand, DmaInputs, DmaIssue};
use crate::hardware::soc::system_bus::{BusOwner, SystemBus};
use crate::hardware::soc::types::OpStatus;

use super::{ARRAY_SIZE, INNER_DIM, SystolicArray};

// 16바이트(= u32 4개) 단위 DMA 전송 블록 수
const A_BLOCKS: usize = (ARRAY_SIZE * INNER_DIM) / 4;
const B_BLOCKS: usize = (INNER_DIM * ARRAY_SIZE) / 4;
const C_BLOCKS: usize = (ARRAY_SIZE * ARRAY_SIZE) / 4;
const ROW_BLOCKS: usize = ARRAY_SIZE / 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LoadTarget {
    MatrixA,
    MatrixB,
}

impl SystolicArray {
    pub(super) fn step_load(&mut self, bus: &mut SystemBus, target: LoadTarget) -> bool {
        let (base_addr, block_count, stride_bytes) = match target {
            LoadTarget::MatrixA => (self.addr_a, A_BLOCKS, self.stride_a as usize),
            LoadTarget::MatrixB => (self.addr_b, B_BLOCKS, self.stride_b as usize),
        };

        let start = self.dma.is_ready_for_start().then_some(DmaCommand::Read {
            base_addr,
            block_count,
            row_blocks: ROW_BLOCKS,
            stride_bytes,
        });

        let collect_data = match self.dma.collect_req() {
            Some(DmaCollect::Read { addr, .. }) => {
                match bus.collect_read(BusOwner::SystolicDma, addr) {
                    OpStatus::Complete(block) => Some(block),
                    OpStatus::Busy => None,
                }
            }
            _ => None,
        };

        let issue_accepted = match self.dma.issue_req() {
            Some(DmaIssue::Read { addr }) => {
                matches!(
                    bus.issue_read(BusOwner::SystolicDma, addr),
                    OpStatus::Complete(())
                )
            }
            _ => false,
        };

        let (out, next_dma) = self.dma.evaluate(&DmaInputs {
            start,
            issue_accepted,
            collect_data,
            collect_write_ack: false,
            flush: false,
        });
        self.dma.commit(next_dma);

        if let Some((block_idx, block)) = out.completed_read {
            self.unpack_to_scratchpad(target, block_idx, &block);
        }

        out.done
    }

    pub(super) fn step_store(&mut self, bus: &mut SystemBus) -> bool {
        let start = self.dma.is_ready_for_start().then_some(DmaCommand::Write {
            base_addr: self.addr_c,
            block_count: C_BLOCKS,
            row_blocks: ROW_BLOCKS,
            stride_bytes: self.stride_c as usize,
        });

        let collect_write_ack = match self.dma.collect_req() {
            Some(DmaCollect::Write { addr }) => {
                matches!(
                    bus.collect_write(BusOwner::SystolicDma, addr),
                    OpStatus::Complete(())
                )
            }
            _ => false,
        };

        let issue_accepted = match self.dma.issue_req() {
            Some(DmaIssue::Write { addr, block_idx }) => {
                let block = self.pack_psum_block(block_idx);
                matches!(
                    bus.issue_write(BusOwner::SystolicDma, addr, &block),
                    OpStatus::Complete(())
                )
            }
            _ => false,
        };

        let (out, next_dma) = self.dma.evaluate(&DmaInputs {
            start,
            issue_accepted,
            collect_data: None,
            collect_write_ack,
            flush: false,
        });
        self.dma.commit(next_dma);

        out.done
    }

    fn unpack_to_scratchpad(&mut self, target: LoadTarget, block_idx: usize, block: &[u8; 16]) {
        let boundary = match target {
            LoadTarget::MatrixA => INNER_DIM,
            LoadTarget::MatrixB => ARRAY_SIZE,
        };
        let elem_start = block_idx * 4;
        let row = elem_start / boundary;
        let col_base = elem_start % boundary;

        for (i, bytes) in block.as_chunks::<4>().0.iter().enumerate() {
            let val = u32::from_le_bytes(*bytes);
            match target {
                LoadTarget::MatrixA => self.scratchpad.write_a(row, col_base + i, val),
                LoadTarget::MatrixB => self.scratchpad.write_b(col_base + i, row, val),
            }
        }
    }

    fn pack_psum_block(&self, block_idx: usize) -> [u8; 16] {
        let elem_start = block_idx * 4;
        let row = elem_start / ARRAY_SIZE;
        let col = elem_start % ARRAY_SIZE;

        let mut block = [0u8; 16];
        for i in 0..4 {
            let val = self.pes[row][col + i].psum as u32;
            block[i * 4..(i + 1) * 4].copy_from_slice(&val.to_le_bytes());
        }
        block
    }
}

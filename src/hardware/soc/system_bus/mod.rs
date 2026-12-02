// src/hardware/soc/system_bus/mod.rs
use crate::RAM_SIZE;
use crate::hardware::mmio_device::MmioDevice;
use crate::hardware::soc::memory::{DRAM_BASE, Dram};
use crate::hardware::soc::types::OpStatus;

pub type MmioEntry<'d> = (u32, u32, &'d mut dyn MmioDevice);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusOwner {
    None,
    ICache,
    DCache,
    SystolicDma,
    VirtioDma,
}

#[derive(Debug, Clone, Copy)]
enum MmioHit {
    Internal { idx: usize, offset: u32 },
    External { idx: usize, offset: u32 },
}

pub struct SystemBus<'a, 'b, 'c> {
    pub owner: BusOwner,
    pub dram: &'a mut Dram,
    pub internal_mmio: &'a mut [MmioEntry<'b>],
    pub external_mmio: &'a mut [MmioEntry<'c>],
}

impl<'a, 'b, 'c> SystemBus<'a, 'b, 'c> {
    pub fn new(
        owner: BusOwner,
        dram: &'a mut Dram,
        internal_mmio: &'a mut [MmioEntry<'b>],
        external_mmio: &'a mut [MmioEntry<'c>],
    ) -> Self {
        Self {
            owner,
            dram,
            internal_mmio,
            external_mmio,
        }
    }

    // ========================================================================
    // 1. Split-Phase DRAM 버스 인터페이스
    // ========================================================================

    pub fn issue_read(&mut self, owner: BusOwner, addr: u32) -> OpStatus<()> {
        self.execute_dram_op(owner, addr, |dram, base| dram.issue_read(base))
    }

    pub fn collect_read(&mut self, owner: BusOwner, addr: u32) -> OpStatus<[u8; 16]> {
        self.execute_dram_op(owner, addr, |dram, base| dram.collect_read(base))
    }

    pub fn issue_write(&mut self, owner: BusOwner, addr: u32, block: &[u8; 16]) -> OpStatus<()> {
        self.execute_dram_op(owner, addr, |dram, base| dram.issue_write(base, block))
    }

    pub fn collect_write(&mut self, owner: BusOwner, addr: u32) -> OpStatus<()> {
        self.execute_dram_op(owner, addr, |dram, base| dram.collect_write(base))
    }

    pub fn reset(&mut self) {
        self.owner = BusOwner::None;
    }

    fn execute_dram_op<T, F>(&mut self, owner: BusOwner, addr: u32, op: F) -> OpStatus<T>
    where
        F: FnOnce(&mut Dram, u32) -> OpStatus<T>,
    {
        let dram_offset = Self::dram_offset(addr).unwrap_or_else(|| {
            panic!(
                "\n[SystemBus Exception] DRAM 영역 이탈 (0x{:08X})!\n\
                 -> 스택 오버플로우 또는 C 코드 포인터 에러입니다.",
                addr
            )
        });

        self.owner = owner;
        let base_addr = dram_offset & !0xF;
        op(self.dram, base_addr)
    }

    // ========================================================================
    // 2. MMIO 주소 디코딩 및 라우팅
    // ========================================================================

    pub fn is_mmio(&self, addr: u32) -> bool {
        self.decode_mmio(addr).is_some()
    }

    pub fn read_mmio(&mut self, addr: u32) -> u32 {
        self.decode_mmio(addr)
            .map(|hit| self.read_mmio_hit(hit))
            .unwrap_or(0)
    }

    pub fn write_mmio(&mut self, addr: u32, value: u32) -> Result<u32, String> {
        match self.decode_mmio(addr) {
            Some(MmioHit::Internal { idx, offset }) => {
                self.internal_mmio[idx].2.write(offset, value)?;
                Ok(0)
            }
            Some(MmioHit::External { idx, offset }) => {
                self.external_mmio[idx].2.write(offset, value)?;
                Ok(0)
            }
            None => Err(format!("Invalid MMIO write address: 0x{:08X}", addr)),
        }
    }

    fn decode_mmio(&self, addr: u32) -> Option<MmioHit> {
        if let Some((idx, offset)) = Self::find_in_table(self.internal_mmio, addr) {
            return Some(MmioHit::Internal { idx, offset });
        }
        if let Some((idx, offset)) = Self::find_in_table(self.external_mmio, addr) {
            return Some(MmioHit::External { idx, offset });
        }
        None
    }

    fn read_mmio_hit(&mut self, hit: MmioHit) -> u32 {
        match hit {
            MmioHit::Internal { idx, offset } => {
                self.internal_mmio[idx].2.read(offset).unwrap_or(0)
            }
            MmioHit::External { idx, offset } => {
                self.external_mmio[idx].2.read(offset).unwrap_or(0)
            }
        }
    }

    fn find_in_table(table: &[MmioEntry<'_>], addr: u32) -> Option<(usize, u32)> {
        table.iter().enumerate().find_map(|(idx, (base, size, _))| {
            Self::offset_in_range(addr, *base, *size).map(|offset| (idx, offset))
        })
    }

    // ========================================================================
    // 3. 주소 범위 헬퍼 & 동기 백도어 (ELF 로더 / MMU 페이지워크용)
    // ========================================================================

    #[inline]
    fn offset_in_range(addr: u32, base: u32, size: u32) -> Option<u32> {
        addr.checked_sub(base).filter(|&offset| offset < size)
    }

    #[inline]
    fn dram_offset(addr: u32) -> Option<u32> {
        Self::offset_in_range(addr, DRAM_BASE, RAM_SIZE as u32)
    }

    pub fn write_paddr_sync(&mut self, addr: u32, data: &[u8]) {
        if self.is_mmio(addr) {
            // (필요 시 MMIO 동기 쓰기 처리)
        } else if Self::dram_offset(addr).is_some() {
            self.dram.load_firmware(addr, data);
        }
    }

    pub fn write_paddr_u32_sync(&mut self, addr: u32, val: u32) {
        self.write_paddr_sync(addr, &val.to_le_bytes());
    }

    pub fn read_paddr_u32_sync(&mut self, addr: u32) -> Result<u32, String> {
        if let Some(hit) = self.decode_mmio(addr) {
            Ok(self.read_mmio_hit(hit))
        } else if let Some(offset) = Self::dram_offset(addr) {
            Ok(self.dram.load32(offset))
        } else {
            Err(format!("Invalid DRAM read address: 0x{:08X}", addr))
        }
    }
}

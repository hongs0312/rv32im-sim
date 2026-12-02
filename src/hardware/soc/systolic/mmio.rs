use crate::hardware::mmio_device::MmioDevice;

use super::{CTRL_START, SystolicArray};

impl MmioDevice for SystolicArray {
    fn read(&mut self, offset: u32) -> Result<u32, String> {
        match offset {
            0x00 => Ok(self.status()),
            0x20 => Ok(self.global_time),
            _ => Err(format!(
                "Invalid Systolic MMIO read offset: 0x{:02X}",
                offset
            )),
        }
    }

    fn write(&mut self, offset: u32, value: u32) -> Result<(), String> {
        match offset {
            0x04 => self.addr_a = value,
            0x08 => self.addr_b = value,
            0x0C => self.addr_c = value,
            0x10 => {
                if (value & CTRL_START) != 0 {
                    self.start_with_ctrl(value);
                }
            }
            0x14 => self.stride_a = value,
            0x18 => self.stride_b = value,
            0x1C => self.stride_c = value,
            _ => {
                return Err(format!(
                    "Invalid Systolic MMIO write offset: 0x{:02X}",
                    offset
                ));
            }
        }
        Ok(())
    }
}

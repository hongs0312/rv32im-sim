#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum PrivilegeMode {
    User = 0b00,       // 일반 애플리케이션 모드 (U-Mode)
    Supervisor = 0b01, // OS 커널 모드 (S-Mode)
    Machine = 0b11,    // 최상위 하드웨어/펌웨어 모드 (M-Mode)
}

impl PrivilegeMode {
    pub fn from_bits(bits: u32) -> Self {
        match bits & 0b11 {
            0b00 => Self::User,
            0b01 => Self::Supervisor,
            _ => Self::Machine,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trap {
    pub cause: u32, // scause 또는 mcause에 들어갈 예외 번호
    pub tval: u32,  // stval 또는 mtval에 들어갈 문제의 가상 주소/명령어
}

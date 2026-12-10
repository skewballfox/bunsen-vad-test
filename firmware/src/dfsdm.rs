//! DFSDM1 setup for the CCA02M2's PDM mic, shared by the mic binaries (`#[path]`-included).
//!
//! Wiring (see MIC-BRINGUP.md): PE9 = DFSDM1_CKOUT (mic clock), PE7 = DFSDM1_DATIN2 (mic data),
//! both AF3. Runs on the reset clock: HSI 64 MHz, all bus prescalers /1, so DFSDM's kernel clock
//! is PCLK2 = 64 MHz. 64 MHz / 32 = 2 MHz mic clock; Sinc3 with decimation 125 gives 16 kHz.
//!
//! M1's L/R pin is pulled to GND on the shield, so per the MP34DT06J datasheet (Figure 2) it drives
//! the line while the clock is low and the data is read on the rising edge: channel 2, filter 0.
//! Filter 1 optionally reads the same pin on the falling edge (channel 1 with CHINSEL), which with
//! one mic only sees the line holding M1's last bit.
//!
//! Register addresses and bit positions are from RM0433 (STM32H742/743/750/753 reference manual),
//! cross-checked against the `stm32h7` register crate.
#![allow(dead_code)]

use core::ptr;

const RCC: usize = 0x5802_4400;
const RCC_AHB4ENR: usize = RCC + 0x0E0;
const RCC_APB2ENR: usize = RCC + 0x0F0;
const GPIOEEN: u32 = 1 << 4;
const DFSDM1EN: u32 = 1 << 28;

const GPIOE: usize = 0x5802_1000;
const GPIO_MODER: usize = 0x00;
const GPIO_OSPEEDR: usize = 0x08;
const GPIO_AFRL: usize = 0x20;
const GPIO_AFRH: usize = 0x24;
const AF_DFSDM1: u32 = 3;

const DFSDM1: usize = 0x4001_7000;
/// Channel y's CFGR1 and CFGR2.
const fn ch_cfgr1(y: usize) -> usize {
    DFSDM1 + 0x20 * y
}
const fn ch_cfgr2(y: usize) -> usize {
    DFSDM1 + 0x20 * y + 0x04
}
// CHyCFGR1 fields.
const SITP_SPI_RISING: u32 = 0b00;
const SITP_SPI_FALLING: u32 = 0b01;
const SPICKSEL_CKOUT: u32 = 0b01 << 2;
const CHEN: u32 = 1 << 7;
const CHINSEL: u32 = 1 << 8;
const fn ckoutdiv(div: u32) -> u32 {
    (div - 1) << 16
}
const DFSDMEN: u32 = 1 << 31;

/// Filter x's registers.
const fn flt(x: usize, offset: usize) -> usize {
    DFSDM1 + 0x100 + 0x80 * x + offset
}
const FLT_CR1: usize = 0x00;
const FLT_CR2: usize = 0x04;
const FLT_ISR: usize = 0x08;
const FLT_ICR: usize = 0x0C;
const FLT_FCR: usize = 0x14;
const FLT_RDATAR: usize = 0x1C;
// FLTxCR1 fields.
const DFEN: u32 = 1 << 0;
const RSWSTART: u32 = 1 << 17;
const RCONT: u32 = 1 << 18;
const fn rch(ch: u32) -> u32 {
    ch << 24
}
const FAST: u32 = 1 << 29;
// FLTxCR2 fields.
const REOCIE: u32 = 1 << 1;
// FLTxISR fields.
const REOCF: u32 = 1 << 1;
const ROVRF: u32 = 1 << 3;
const CLRROVRF: u32 = 1 << 3;

/// 64 MHz / 32 = 2 MHz mic clock (the MP34DT06J accepts 1.2 to 3.25 MHz).
pub const CLOCK_DIV: u32 = 32;
/// 2 MHz / 125 = 16 kHz.
pub const DECIMATION: u32 = 125;
pub const SAMPLE_RATE: u32 = 64_000_000 / CLOCK_DIV / DECIMATION;
/// Sinc3 full scale is DECIMATION³ = 1 953 125, about 2^21: fits the 24-bit output unshifted.
pub const FULL_SCALE: i32 = (DECIMATION as i32).pow(3);

/// The rising-edge filter: M1's data.
pub const MIC: usize = 0;
/// The falling-edge filter, when `setup(true)`.
pub const OTHER_EDGE: usize = 1;

fn read(addr: usize) -> u32 {
    // SAFETY: called only with peripheral register addresses from RM0433.
    unsafe { ptr::read_volatile(addr as *const u32) }
}
fn write(addr: usize, value: u32) {
    // SAFETY: as `read`.
    unsafe { ptr::write_volatile(addr as *mut u32, value) }
}
fn modify(addr: usize, f: impl FnOnce(u32) -> u32) {
    write(addr, f(read(addr)));
}

/// Starts the mic clock and continuous conversion on filter 0 (rising edge), and on filter 1
/// (falling edge) if `both_edges`. With `interrupt`, filter 0 raises DFSDM1_FLT0 per sample.
pub fn setup(both_edges: bool, interrupt: bool) {
    modify(RCC_AHB4ENR, |v| v | GPIOEEN);
    modify(RCC_APB2ENR, |v| v | DFSDM1EN);
    // Read back so the clocks are on before the first register access.
    let _ = read(RCC_APB2ENR);

    // PE7 and PE9: alternate function mode (0b10), AF3, high speed for PE9's 2 MHz clock.
    modify(GPIOE + GPIO_MODER, |v| {
        v & !(0b11 << 14 | 0b11 << 18) | 0b10 << 14 | 0b10 << 18
    });
    modify(GPIOE + GPIO_OSPEEDR, |v| v & !(0b11 << 18) | 0b10 << 18);
    modify(GPIOE + GPIO_AFRL, |v| v & !(0xF << 28) | AF_DFSDM1 << 28);
    modify(GPIOE + GPIO_AFRH, |v| v & !(0xF << 4) | AF_DFSDM1 << 4);

    // Channels: SPI input clocked by our own CKOUT. No offset, no right shift.
    write(ch_cfgr2(2), 0);
    write(ch_cfgr1(2), SPICKSEL_CKOUT | SITP_SPI_RISING | CHEN);
    if both_edges {
        write(ch_cfgr2(1), 0);
        write(ch_cfgr1(1), SPICKSEL_CKOUT | SITP_SPI_FALLING | CHINSEL | CHEN);
    }

    // Filters: Sinc3, decimation 125, integrator off (IOSR = 0 means ×1).
    let fcr = (3 << 29) | ((DECIMATION - 1) << 16);
    let filters: &[(usize, u32)] = if both_edges { &[(0, 2), (1, 1)] } else { &[(0, 2)] };
    for &(x, ch) in filters {
        write(flt(x, FLT_FCR), fcr);
        write(flt(x, FLT_CR1), rch(ch) | RCONT | FAST);
    }
    if interrupt {
        write(flt(MIC, FLT_CR2), REOCIE);
    }

    // CKOUT divider and the global enable live in channel 0's CFGR1. This starts the mic clock.
    write(ch_cfgr1(0), ckoutdiv(CLOCK_DIV) | DFSDMEN);

    for &(x, _) in filters {
        modify(flt(x, FLT_CR1), |v| v | DFEN);
        modify(flt(x, FLT_CR1), |v| v | RSWSTART);
    }
}

/// What one poll of a filter found.
pub struct Poll {
    pub sample: Option<i32>,
    pub overrun: bool,
}

/// Takes filter `x`'s next sample, if one is ready, and clears its overrun flag.
pub fn poll(x: usize) -> Poll {
    let isr = read(flt(x, FLT_ISR));
    let overrun = isr & ROVRF != 0;
    if overrun {
        write(flt(x, FLT_ICR), CLRROVRF);
    }
    // Reading RDATAR clears REOCF. RDATA is bits 31:8, signed: shift right arithmetically.
    let sample = (isr & REOCF != 0).then(|| (read(flt(x, FLT_RDATAR)) as i32) >> 8);
    Poll { sample, overrun }
}

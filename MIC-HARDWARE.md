# Microphone hardware for the NUCLEO-H753ZI

Notes from 2026-11-26, on getting a mic into the board for live VAD input.

## The problem: the X-NUCLEO-CCA02M2 doesn't plug in

The X-NUCLEO-CCA02M2 (2× MP34DT06J PDM MEMS mics, room for 4) is an ST mic shield, but it's laid
out for **Nucleo-64** boards. The NUCLEO-H753ZI is a **Nucleo-144**, so the pins don't line up.
This is known: an ST moderator answered the same complaint (H743ZI) by saying morpho header
connectors must be soldered onto the Nucleo's footprint
(<https://community.st.com/mems-sensors-48/stm32h743zit6-nucleo-h743zi-not-compatible-with-the-expansion-board-x-nucleo-cca02m2-18424>).
ST's examples (X-CUBE-MEMSMIC1) target the NUCLEO-L476RG / F4 Nucleo-64s, not the H7.

## Plan A: jumper-wire the CCA02M2 to DFSDM

Four wires, no headers on the Nucleo. The mics are 3.3 V parts: power from **3V3, not 5V**.

| Signal | Shield | H753ZI pin |
|---|---|---|
| Power | 3V3 | 3V3 |
| Ground | GND | GND |
| PDM clock | clock line, via SB12 | **PE9**, DFSDM1_CKOUT, AF3 |
| PDM data (M1+M2) | data line, via SB16 | **PE7**, DFSDM1_DATIN2, AF3 |

- Pins avoid the Ethernet RMII pins on this board (PA1, PA2, PA7, PB13, PC1, PC4, PC5, PG11, PG13)
  and PC2/PC3 (analog-switch pads on the H7). PE9 should be Zio D6. Check the header tables in
  UM2407 before wiring.
- Both mics share one data line: one is sampled on the rising clock edge, one on the falling edge.
  DFSDM channel 2 reads PE7 directly, and channel 1 reads the same pin (CHINSEL) on the other edge.
- Shield bridges for DFSDM, from ST's guides for the L4 Nucleo: **close SB12, SB16**; **open SB7,
  SB15, SB17** (close SB17 only for mics 3/4). The sources disagree slightly on SB17. Confirm
  against UM2631 §2.3 and the schematic, which also show which header pin each bridge goes to.
  st.com blocks scripted downloads, so open it in a browser.
- Clocking: CKOUT 2.048 MHz, sinc filter decimation 128 → 16 kHz, Silero's rate. DMA into a ring
  buffer.

## Plan B (fallback): INMP441 I2S mic breakout

Use this if the bridge soldering or DFSDM goes badly. The INMP441 is a cheap (a few dollars)
digital MEMS mic that outputs **I2S PCM**, so there's no PDM decimation to configure. The H7 just
receives samples. One mic is enough for VAD.

Breakout pins: VDD (1.8–3.3 V), GND, SCK (bit clock), WS (word select / LRCLK), SD (data),
L/R (channel select).

| INMP441 | H753ZI pin | Function |
|---|---|---|
| VDD | 3V3 | |
| GND | GND | |
| L/R | GND | mic sends in the **left** slot |
| SCK | **PE5** | SAI1_SCK_A, AF6 |
| WS | **PE4** | SAI1_FS_A, AF6 |
| SD | **PE6** | SAI1_SD_A, AF6 |

- SAI1 block A as master receiver, I2S standard, 32-bit slots, 2 slots, keep the left slot. Data
  is 24 bits, MSB first, in the top of each 32-bit slot: shift right 8, sign-preserving.
- Frame: fs = 16 kHz, SCK = 64 × fs = 1.024 MHz (the INMP441 wants SCK 64× WS, within roughly
  0.5–3.2 MHz).
- The mic tri-states SD outside its slot. Its datasheet recommends a ~100 kΩ pull-down on SD.
  Many breakouts don't have one, so add one if the right slot reads noise (it's discarded anyway).
- Alternatives if PE4–PE6 are inconvenient: SPI3/I2S3 (CK PC10, SDI PC11, WS PA15 or PA4, all
  AF6). Avoid SPI2's SDI on PB14 (the red user LED on this board) and PC2.
- Pin functions come from embassy's `stm32-data-generated` `STM32H753ZI.json`. Check which header
  each pin is on in UM2407.

## Parts

- Jumper wires (M-M, M-F, F-F, ~10 cm; keep clock wires short)
- Multimeter with continuity (for checking solder bridges and wiring)
- Flux pen, solder wick, ~0.5 mm solder, fine tip, loupe, tweezers
- Cheap 8-channel 24 MHz logic analyzer (sigrok/PulseView). Probe the clock pin first, before
  debugging firmware.
- Micro-USB data cable (on-board ST-LINK)
- Fallback: an INMP441 breakout, and a 100 kΩ resistor

## References

- UM2631 (CCA02M2 manual): <https://www.st.com/resource/en/user_manual/um2631-getting-started-with-the-digital-mems-microphone-expansion-board-based-on-mp34dt06j-for-stm32-nucleo-stmicroelectronics.pdf>
- UM2407 (STM32H7 Nucleo-144 manual): <https://www.st.com/resource/en/user_manual/um2407-stm32h7-nucleo144-boards-mb1364-stmicroelectronics.pdf>
- Pin alternate functions: <https://raw.githubusercontent.com/embassy-rs/stm32-data-generated/main/data/chips/STM32H753ZI.json>

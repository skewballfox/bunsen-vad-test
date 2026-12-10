# Microphone hardware for the NUCLEO-H753ZI

Notes from 2026-11-26, on getting a mic into the board for live VAD input.
Status and next steps for bring-up are in `MIC-BRINGUP.md`.

## The problem: the X-NUCLEO-CCA02M2 doesn't plug in

The X-NUCLEO-CCA02M2 (2× MP34DT06J PDM MEMS mics, room for 4) is an ST mic shield, but it's laid
out for **Nucleo-64** boards. The NUCLEO-H753ZI is a **Nucleo-144**, so the pins don't line up.
This is known: an ST moderator answered the same complaint (H743ZI) by saying morpho header
connectors must be soldered onto the Nucleo's footprint
(<https://community.st.com/mems-sensors-48/stm32h743zit6-nucleo-h743zi-not-compatible-with-the-expansion-board-x-nucleo-cca02m2-18424>).
ST's examples (X-CUBE-MEMSMIC1) target the NUCLEO-L476RG / F4 Nucleo-64s, not the H7.

## Plan A: jumper-wire the CCA02M2 to DFSDM

**Status 2026-12-06:** wired and checked. SB12 and SB16 closed (factory SB7 left closed, which is
harmless), wires checked at about 0.3 Ω, no 3V3–GND short, 3.3 V measured at shield CN6 pin 4 on ST-LINK USB
power. Next: DFSDM bring-up firmware (clock on PE9, data on PE7).

Four wires, no headers on the Nucleo. The mics are 3.3 V parts: power from **3V3, not 5V**.

| Signal | Shield | H753ZI pin |
|---|---|---|
| Power | 3V3 | 3V3 |
| Ground | GND | GND |
| PDM clock | **CN7 pin 35** (MIC_CLK_NUCLEO, via SB12) | **PE9**, DFSDM1_CKOUT, AF3 |
| PDM data (M1+M2) | **CN10 pin 28** (MIC_PDM12, via SB16) | **PE7**, DFSDM1_DATIN2, AF3 |

Confirmed 2026-12-06 from UM2631 Tables 9/10 and the schematic (pp. 14–15). CN7 is the left
morpho header and CN10 the right one; 3V3 is also on CN6 pin 4 (Arduino power) and GND on CN6
pins 6/7.

Shield setup for 1–2 on-board mics (UM2631 Table 2):
- **Closed:** SB12, SB16. Every other SB (7, 8, 10, 11, 13–21, 24–26) stays **open**.
- Factory state looks like the F4/I2S setup (UM2631 Table 5): SB7, SB11, SB13, SB15 closed. With
  the shield jumper-wired (not stacked), those only tie the mic nets to unused shield header pins,
  and nothing on the shield drives them, so leaving them closed is harmless. Opening them matches
  ST's DFSDM table and avoids conflicts if the shield is ever stacked on a Nucleo-64.
- **J2 on 1-2** (MIC_PDM12 comes from the on-board mic, not the external header). **J3 off.**
  **J1 off** (it powers the Nucleo from the shield's USB).
- **SB9** decides whether you get one mic or two. The on-board mics are on *separate* lines: M1 →
  MIC_PDM12_OB and M2 → MIC_PDM34_OB. Closing SB9 merges M2 onto M1's line (M1 L/R pulled down, M2
  pulled up), so both share one data wire. Leave it open for M1 only, which is enough for VAD.

Continuity facts (shield unpowered, nothing plugged in), useful for checking:
- SB12, SB7 and SB26 share the MIC_CLK_NUCLEO net on one side, so their pads beep against each
  other. That's normal.
- SB17 and SB26 share a header pin (CN9 pin 7, the Arduino side) on their header side, so they
  beep against each other too. That's also normal.
- MIC_CLK_NUCLEO reaches the mics' CLK pins through **R4 = 100 Ω** (a series resistor), so the meter
  may not beep there. Read resistance instead: expect about 100 Ω.
- SB16 closed: CN10-28 beeps against the MIC_PDM12 net (one pad each of SB11 and SB25, and J2 pin 2).

- H753ZI side, confirmed 2026-12-06 from UM2407 Rev 6 Table 21: **PE9 = CN10 pin 4 (Zio D6)**,
  **PE7 = CN10 pin 20 (Zio D41)**. Same column, 8 pairs apart; GND is right there on CN10 pins 17
  and 22. The board doesn't print "D41" on the silkscreen, so count pins from CN10's pin 1 marking.
  Also on the morpho (outer male pins): PE7 = CN12 pin 44, PE9 = CN12 pin 52. PE9 reaches D6 via
  SB28 (ON by default). Power: CN8 pin 7 = 3V3, pins 11/13 = GND. CN8's other column is SDMMC1
  (PC8–PC12, PD2), which isn't used here. UM2407 often truncates on download; retry `wget` until
  `pdftotext` parses it.
- Pins avoid the Ethernet RMII pins on this board (PA1, PA2, PA7, PB13, PC1, PC4, PC5, PG11, PG13)
  and PC2/PC3 (analog-switch pads on the H7). PE9 should be Zio D6. Check the header tables in
  UM2407 before wiring.
- Both mics share one data line: one is sampled on the rising clock edge, one on the falling edge.
  DFSDM channel 2 reads PE7 directly, and channel 1 reads the same pin (CHINSEL) on the other edge.
- SB17 closes only for 4-mic acquisition (UM2631 Table 3). It's MIC_PDM34 to DFSDM, landing on
  CN10 pin 25. The UM2631 PDF downloads fine with curl and a browser User-Agent; read it with
  `pdftotext -layout`.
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

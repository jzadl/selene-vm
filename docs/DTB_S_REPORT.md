# Firmware S DTB report

- **Provenance:** `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts)`
- **Fidelity:** `FAITHFUL` for values read from the real DTB; `STUB`/`SPEC` for QEMU replacements.
- **DTB decompiler:** `dtc` (`FAITHFUL`); see `reports/s-dtb-decompile.json`. A Python `fdt` result would be labelled STUB and never claimed as `dtc` success.
- **DTS:** `reports/s-dtb.dts`.
- **Nodes parsed:** 572
- **CPU nodes:** 8; compatible values: arm,cortex-a55, arm,cortex-a75
- **chosen/bootargs:** `console=tty0 console=ttyS0,921600n1 root=/dev/ram vmalloc=400M slub_debug=OFZPU swiotlb=noforce cgroup.memory=nosocket,nokmem firmware_class.path=/vendor/firmware page_owner=on loop.max_part=7`

## Memory and reserved-memory regions

| Node | reg | Base | Size | Provenance |
| --- | --- | --- | --- | --- |
| `/memory` | from DTB | `0x40000000` | `0x3e605000` | `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/memory:reg:line 230 = <0x00 0x40000000 0x00 0x3e605000>` |

## Interrupt map (first entries)

- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/cache_parity:interrupts:line 221 = <0x00 0x16 0x04 0x00 0x17 0x04 0x00 0x18 0x04 0x00 0x19 0x04 0x00 0x1a 0x04 0x00 0x1b 0x04 0x00 0x1c 0x04 0x00 0x1d 0x04 0x00 0x13 0x04>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/mobicore:interrupts:line 240 = <0x00 0x129 0x01>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/tee_sanity:interrupts:line 245 = <0x00 0x12a 0x01>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/utos:interrupts:line 250 = <0x00 0x12b 0x01 0x00 0x12c 0x01>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pmu:interrupts:line 259 = <0x01 0x07 0x08>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/dsu-pmu-0:interrupts:line 265 = <0x00 0x12 0x04>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/interrupt-controller:interrupts:line 350 = <0x01 0x09 0x04>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/timer:interrupts:line 377 = <0x01 0x0d 0x08 0x01 0x0e 0x08 0x01 0x0b 0x08 0x01 0x0a 0x08>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/infracfg_ao@10001000:interrupts:line 385 = <0x00 0x47 0x01>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/scp@10500000:interrupts:line 407 = <0x00 0xcd 0x04>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pinctrl:interrupts:line 495 = <0x00 0xba 0x04>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/sleep@10006000:interrupts:line 915 = <0x00 0xc3 0x08>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/toprgu@10007000:interrupts:line 922 = <0x00 0x9c 0x08>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/apxgpt@10008000:interrupts:line 951 = <0x00 0xb9 0x08>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/hacc@1000a000:interrupts:line 958 = <0x00 0xcb 0x08>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/apirq@1000b000:interrupts:line 964 = <0x00 0xba 0x04>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pwrap@1000d000:interrupts:line 983 = <0x00 0xc2 0x04>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pwrap@1000d000/mt6358-pmic:interrupts:line 992 = <0x90 0x04 0x90 0x00>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pwrap@1000d000/mt6358-pmic/mt-pmic:interrupts:line 1004 = <0x30 0x04 0x32 0x04 0x31 0x04 0x33 0x04 0x70 0x04 0x71 0x04 0x52 0x04 0x53 0x04>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pwrap@1000d000/mt6358-pmic/mt6358_rtc:interrupts:line 1433 = <0x40 0x00>`

## UART nodes

- `/dma-controller@11000980`: compatible `"mediatek,mt6577-uart-dma"`, reg `<0x00 0x11000980 0x00 0x80 0x00 0x11000a00 0x00 0x80 0x00 0x11000a80 0x00 0x80 0x00 0x11000b00 0x00 0x80>`
- `/serial@11002000`: compatible `"mediatek,mt6577-uart"`, reg `<0x00 0x11002000 0x00 0x1000>`
- `/serial@11003000`: compatible `"mediatek,mt6577-uart"`, reg `<0x00 0x11003000 0x00 0x1000>`

## MSDC / storage nodes

- `/pinctrl/msdc0@default`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@default/pins_cmd`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@default/pins_dat`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@default/pins_clk`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@default/pins_rst`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@default/pins_ds`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@hs400`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@hs400/pins_cmd`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@hs400/pins_dat`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@hs400/pins_clk`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@hs400/pins_rst`: compatible `TODO(verify)`, reg `TODO(verify)`
- `/pinctrl/msdc0@hs400/pins_ds`: compatible `TODO(verify)`, reg `TODO(verify)`

## PMIC / regulator nodes

- `/pwrap@1000d000`: compatible `"mediatek,mt6768-pwrap"`
- `/pwrap@1000d000/mt6358-pmic`: compatible `"mediatek,mt6358-pmic"`
- `/pwrap@1000d000/mt6358-pmic/mt-pmic`: compatible `"mediatek,mt-pmic"`
- `/pwrap@1000d000/mt6358-pmic/mt635x-auxadc`: compatible `"mediatek,mt6358-auxadc"`
- `/pwrap@1000d000/mt6358-pmic/mt635x-auxadc/batadc`: compatible `TODO(verify)`
- `/pwrap@1000d000/mt6358-pmic/mt635x-auxadc/vcdt`: compatible `TODO(verify)`
- `/pwrap@1000d000/mt6358-pmic/mt635x-auxadc/bat_temp`: compatible `TODO(verify)`
- `/pwrap@1000d000/mt6358-pmic/mt635x-auxadc/chip_temp`: compatible `TODO(verify)`
- `/pwrap@1000d000/mt6358-pmic/mt635x-auxadc/vcore_temp`: compatible `TODO(verify)`
- `/pwrap@1000d000/mt6358-pmic/mt635x-auxadc/vproc_temp`: compatible `TODO(verify)`
- `/pwrap@1000d000/mt6358-pmic/mt635x-auxadc/vgpu_temp`: compatible `TODO(verify)`
- `/pwrap@1000d000/mt6358-pmic/mt635x-auxadc/accdet`: compatible `TODO(verify)`

## GIC / timer nodes

- `/interrupt-controller`: compatible `"arm,gic-v3"`
- `/gic500@0c000000`: compatible `"mediatek,gic500"`
- `/gic_cpu@0c400000`: compatible `"mediatek,gic_cpu"`
- `/timer`: compatible `"arm,armv8-timer"`
- `/sys_timer@10017000`: compatible `"mediatek,sys_timer"`
- `/gauge_timer`: compatible `"mediatek,gauge_timer_service"`

## Reserved-memory nodes

- `/reserved-memory`: reg `TODO(verify)`
- `/reserved-memory/reserve-memory-ssmr`: reg `TODO(verify)`
- `/reserved-memory/zmc-default`: reg `TODO(verify)`
- `/reserved-memory/reserve-memory-sspm_share`: reg `TODO(verify)`
- `/reserved-memory/reserve-memory-scp_share`: reg `TODO(verify)`
- `/reserved-memory/ion-carveout-heap`: reg `TODO(verify)`
- `/reserved-memory/consys-reserve-memory`: reg `TODO(verify)`
- `/reserved-memory/wifi-reserve-memory`: reg `TODO(verify)`
- `/reserved-memory/soter-shared-mem`: reg `TODO(verify)`

## TODO(verify)

- QEMU GICv3, arch timer, PL011, and virtio-mmio replacements are SPEC/STUB, not hardware facts.
- The MT6768 clocks, regulators, PMIC driver semantics, and MSDC timing remain TODO(verify) with a real kernel/driver source.

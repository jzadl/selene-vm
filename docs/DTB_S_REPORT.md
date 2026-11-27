# Firmware S DTB report

- **Provenance:** `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts)`
- **Fidelity:** `FAITHFUL` for values read from the real DTB; `STUB`/`SPEC` for QEMU replacements.
- **DTB decompiler:** see `reports/s-dtb-decompile.json`.
- **DTS:** `reports/s-dtb.dts`.
- **Nodes parsed:** 572
- **CPU nodes:** 8; compatible values: arm,cortex-a55, arm,cortex-a75
- **chosen/bootargs:** `console=tty0 console=ttyS0,921600n1 root=/dev/ram vmalloc=400M slub_debug=OFZPU swiotlb=noforce cgroup.memory=nosocket,nokmem firmware_class.path=/vendor/firmware page_owner=on loop.max_part=7`

## Memory and reserved-memory regions

| Node | reg | Base | Size | Provenance |
| --- | --- | --- | --- | --- |
| `/memory` | from DTB | `0x40000000` | `0x3e605000` | `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/memory:reg:line 200 = <0x0 0x40000000 0x0 0x3E605000>` |

## Interrupt map (first entries)

- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/cache_parity:interrupts:line 192 = <0x0 0x16 0x4 0x0 0x17 0x4 0x0 0x18 0x4 0x0 0x19 0x4 0x0 0x1A 0x4 0x0 0x1B 0x4 0x0 0x1C 0x4 0x0 0x1D 0x4 0x0 0x13 0x4>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/mobicore:interrupts:line 208 = <0x0 0x129 0x1>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/tee_sanity:interrupts:line 212 = <0x0 0x12A 0x1>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/utos:interrupts:line 216 = <0x0 0x12B 0x1 0x0 0x12C 0x1>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pmu:interrupts:line 223 = <0x1 0x7 0x8>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/dsu-pmu-0:interrupts:line 228 = <0x0 0x12 0x4>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/interrupt-controller:interrupts:line 302 = <0x1 0x9 0x4>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/timer:interrupts:line 326 = <0x1 0xD 0x8 0x1 0xE 0x8 0x1 0xB 0x8 0x1 0xA 0x8>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/infracfg_ao@10001000:interrupts:line 333 = <0x0 0x47 0x1>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/scp@10500000:interrupts:line 352 = <0x0 0xCD 0x4>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pinctrl:interrupts:line 426 = <0x0 0xBA 0x4>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/sleep@10006000:interrupts:line 755 = <0x0 0xC3 0x8>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/toprgu@10007000:interrupts:line 761 = <0x0 0x9C 0x8>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/apxgpt@10008000:interrupts:line 785 = <0x0 0xB9 0x8>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/hacc@1000a000:interrupts:line 791 = <0x0 0xCB 0x8>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/apirq@1000b000:interrupts:line 796 = <0x0 0xBA 0x4>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pwrap@1000d000:interrupts:line 812 = <0x0 0xC2 0x4>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pwrap@1000d000/mt6358-pmic:interrupts:line 820 = <0x90 0x4 0x90 0x0>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pwrap@1000d000/mt6358-pmic/mt-pmic:interrupts:line 831 = <0x30 0x4 0x32 0x4 0x31 0x4 0x33 0x4 0x70 0x4 0x71 0x4 0x52 0x4 0x53 0x4>`
- `FIRMWARE:s (14.0.7.0.TKUMIXM_boot.img:s-dtb.dts):/pwrap@1000d000/mt6358-pmic/mt6358_rtc:interrupts:line 1202 = <0x40 0x0>`

## UART nodes

- `/dma-controller@11000980`: compatible `"mediatek,mt6577-uart-dma"`, reg `<0x0 0x11000980 0x0 0x80 0x0 0x11000A00 0x0 0x80 0x0 0x11000A80 0x0 0x80 0x0 0x11000B00 0x0 0x80>`
- `/serial@11002000`: compatible `"mediatek,mt6577-uart"`, reg `<0x0 0x11002000 0x0 0x1000>`
- `/serial@11003000`: compatible `"mediatek,mt6577-uart"`, reg `<0x0 0x11003000 0x0 0x1000>`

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

# ESP32-S3-Touch-LCD-1.85C 硬件描述汇总（V1）

> 来源：微雪官方文档站 <https://docs.waveshare.net/ESP32-S3-Touch-LCD-1.85C/>
> （总览 / 相关资料 / 固件烧录 / Arduino / ESP-IDF / AI 教程 / FAQ / 技术支持，
> 及该站「相关资料」页所链的 V1 原理图 PDF）。抓取整理日期：2026-12-18。
> 本文仅描述 **V1 版本**硬件（另一版本不在本文范围）。
> 本文为事实参数的汇编与交叉核对，不替代原理图；引脚速查以外的细节请回原理图逐线确认。

## SKU

| SKU | 产品 |
| --- | --- |
| 30683 | ESP32-S3-Touch-LCD-1.85C |
| 30684 | ESP32-S3-Touch-LCD-1.85C-BOX |
| 30685 | ESP32-S3-Touch-LCD-1.85C-BOX-EN |

基础版为 `ESP32-S3-Touch-LCD-1.85C`；带音箱+外配电池版为 `ESP32-S3-Touch-LCD-1.85C-BOX`。

## 产品特性（官网原文要点）

- Xtensa 32 位 LX7 双核处理器，主频高达 240 MHz；
- 2.4 GHz Wi-Fi（802.11 b/g/n）与 Bluetooth 5（LE），板载天线；
- 内置 512 KB SRAM、384 KB ROM，16 MB Flash、8 MB PSRAM；
- 板载 1.85 英寸 LCD 屏，360×360 分辨率，262K 彩色；
- I2C 触摸，支持中断；引出 UART、I2C 及部分 IO；
- 板载音频解码、MIC、RTC、Micro SD 卡座、电池充电管理；
- 支持灵活时钟与多种电源模式（低功耗场景）。

FAQ 补充：Wi-Fi 与蓝牙可同时使用，但**使用音频功能时不能同时开启**（音频占内存较大）；
**不能扩展摄像头**；不插 SD 卡可正常使用，仅 SD 相关功能不可用。

## 主控与存储

| 部件 | 型号/参数 | 备注 |
| --- | --- | --- |
| 主控 | ESP32-S3R8 | 双核 LX7 @240 MHz；芯片丝印见原理图 U4 |
| 片内存储 | 512 KB SRAM、384 KB ROM | 官网产品特性 |
| Flash | 16 MB，W25Q128JVSI | 原理图 U3；示例显示 Flash Size = 16 MB |
| PSRAM | 8 MB（R8，八线） | 原理图总结表将 GPIO33–37 标为内部占用 |
| 无线 | 2.4 GHz Wi-Fi b/g/n、BLE 5 LE | 仅 2.4 GHz（小智配网页亦注明仅支持 2.4G） |
| 天线 | 贴片陶瓷天线 + IPEX 1 代座子（J4） | 拆焊电阻可切换为外部天线（官网资源清单第 11/12 项） |

## 显示与触摸

| 部件 | 描述 |
| --- | --- |
| LCD | 1.85 英寸，360×360，262K 色；接口为 QSPI（见引脚表 SDA0–SDA3/SCK/CS） |
| LCD 驱动 IC | **ST77916**（QSPI）。依据：本地官方 Demo 包内 `esp_lcd_st77916.c/.h` 驱动与根目录 `ST_77916_SPEC_V1_0_20220830` 规格书 PDF；官网文字页本身未写型号 |
| 背光 | BL_PWM = **GPIO5**（原理图总结表）；示例以 PWM 调亮度，UI 有背光亮度滑条 |
| 触摸 | CST816T/S（官网资料页给 CST816S 手册与寄存器说明），I2C 接口、支持中断 |
| 触摸中断 | TP_INT = **GPIO4** |

屏幕为一体式贴合（屏幕与背板胶合），官网 FAQ 明确**避免自行拆卸/撬开胶层**，拆损不予维修。
总览页有「拆后盖、电池安装教程」视频，文字页无步骤文本。

## 音频（V1）

| 元器件 | 型号 | 说明 |
| --- | --- | --- |
| 音频解码器（DAC） | PCM5101APWR | I2S 输入，无 I2C 配置 |
| 功放（PA） | NS8002 | 模拟功放，数字音量走 PCM5101 |
| 音频编码器（ADC） | 无 | 不支持回声消除，单声道录音 |
| 麦克风 | MEMS 数字麦克风 ICS-43434 | I2S 数字麦 |

- 喇叭接口配套 **4 Ω 5 W** 喇叭，仅带音箱（BOX）版本。
- 数字麦引脚：MIC_WS = GPIO2、MIC_SCK = GPIO15、MIC_SD = GPIO39。
- PCM5101 的 I2S 输入：数据 GPIO47、时钟 GPIO48、字时钟 GPIO38（见引脚总表 I2S_DIN/I2S_BCK/I2S_LRCK）。
- 音量调节旋钮：模拟电位器直连功放（V1 资源清单第 9 项）；示例代码无旋钮 ADC 采样。
- 语音示例：唤醒词 “hi esp”，唤醒后背光变暗即可下指令；官网注明播放喇叭时不要同时语音识别。

## 传感器、时钟与 IO 扩展（板载 I2C 设备）

| 器件 | 型号 | 说明 |
| --- | --- | --- |
| 六轴 IMU | **无** | V1 原理图全部 U 器件清点无 IMU（U1 ETA6098、U2 MP1605、U3 W25Q128、U4 ESP32-S3R8、U5 PCF85063、U6 NS8002、U7 PCM5101、U8 TCA9554、U9 ICS-43434），官网 25 项资源清单亦无 IMU。官网 Arduino/ESP-IDF 页的 `QMI8658_Loop()`、陀螺仪、Angular deflection 及尺寸图上带 XYZ 丝印的小芯片，系复用姊妹板 ESP32-S3-Touch-LCD-1.85（非 C）页面素材（图片名 `ESP32-S3-Touch-LCD-1.85-introduction-03`），**不可据此认定本板有 IMU**；本地 V1 Demo 无 IMU 驱动与原理图一致 |
| RTC | PCF85063A（PCF85063ATL）+ 32.768 kHz 晶振 | RTC_INT 网络存在；掉电不保持时间，接 RTC 电池并更新时间后才正常走时 |
| IO 扩展 | TCA9554PWR（8 位，I2C） | 官网示例 `TCA9554PWR_Init(0x00)` 设为输出并做初始状态；LCD_RST/TP_RST/SD_D3/RTC_INT 等位于扩展栏（见引脚表注） |

板载 I2C 设备占用地址（FAQ 原文）：`0x15, 0x20, 0x51`
—— 分别对应 CST816T（0x15）、TCA9554（0x20）、PCF85063（0x51）。

## 存储卡

- Micro SD 卡座 TF-07，SDMMC 接口；官网示例以 **1-bit 模式**挂载：
  `SD_MMC.setPins(clk, cmd, d0)`、`SD_MMC.begin("/sdcard", true)`（官方示例）。
- 识别失败时格式化为 **FAT32**，首次识别失败等待后复位再查看（官网多处提示）。
- 卡座 D1/D2/D3 网络在原理图中存在，其中 SD_D3 与扩展 IO 同行（见引脚表注），
  **不要按 4-bit SDMMC 直接套用**；以官方 1-bit 用法为准。

## 电源与电池

| 项 | 参数 |
| --- | --- |
| 主电源 | MP1605GTF-Z 降压模块，输入 2.3–5.5 V，输出 3.3 V（原理图：0.6×(1+200/44.2)=3.314 V）、最大 2 A |
| 充电管理 | ETA6098（原理图 U1，ISET 一侧 27 kΩ 一类设定；充电电流具体值官网文字页未给） |
| 电池接口 | MX1.25 2PIN 系统电池接口，接 **3.7 V 锂电池**，支持充放电；另有系统电池开关（SW1） |
| 电池检测 | BAT_ADC = **GPIO8**，经电阻分压送 ADC；官方示例 `analogReadMilliVolts(8)` 后 **×3** 得电池电压。GPIO8 若作普通 IO，原理图标注**需拆掉 0 Ω 电阻** |
| RTC 备电 | RTC 电池接口（接可充电 RTC 电池），否则 RTC 掉电丢时间 |
| 指示灯 | 电源指示灯；充电指示灯：接电池时充电常亮、充满熄灭（未接电池时状态不定）；丝印 PWR/CHG |
| 按键 | RESET（CHIP_PU）、BOOT（GPIO0），另有 PWR 电源按键与系统电池开关 |

进入下载模式（FAQ）：长按 BOOT，同时按 RESET，松 RESET，再松 BOOT。
Flash 空白导致 USB 不稳定/反复复位时同样用此法进下载模式后烧录。

## 接口定义（对外连接器）

### I2C 接口（4PIN，VH 型座）

| 丝印 | 功能 | 说明 |
| --- | --- | --- |
| GND | GND | 地 |
| 3V3 | 3V3 | 对外输出 3.3 V |
| SCL | GPIO10 | I2C 时钟线，不可用作普通 GPIO |
| SDA | GPIO11 | I2C 数据线，不可用作普通 GPIO |

官网注：内接其他芯片，**仅允许外接 I2C 设备，不可映射为其他功能**。
注意：官网总览页版本差异表写 V1 的 GPIO10/11 为 NC，但 V1 原理图总结表的 IO10/IO11 行列有
TP_SCL/SDA、RTC_SCL/RTC_SDA、EXIO_SCL/SDA 等内部 I2C 网络，本地 V1 示例的 `I2C_Driver` 亦实际使用
GPIO10/11。结论：**V1 内部总线与外接接口实际走 GPIO10/11；官网差异表的 NC 说法与原理图/示例代码冲突，以后者为准。**

### UART 接口（4PIN）

| 丝印 | 功能 | 说明 |
| --- | --- | --- |
| GND | GND | 地 |
| 3V3 | 3V3 | 对外输出 3.3 V |
| TXD | GPIO43 | UART 发送，或作普通 GPIO |
| RXD | GPIO44 | UART 接收，或作普通 GPIO |

物理顺序（官网接口图，Type-C 两侧）：I2C 侧自外向内 GND→3V3→SDA→SCL；
UART 侧自外向内 RXD→TXD→3V3→GND。

### USB Type-C 接口

| 丝印/网络 | 功能 | 说明 |
| --- | --- | --- |
| 5V | USB_5V | 对外输出 5 V（VBUS） |
| GND | GND | 地 |
| DN | GPIO19 | USB D− 或普通 GPIO |
| DP | GPIO20 | USB D+ 或普通 GPIO |

警告（官网接口表 + 原理图）：GPIO19/20 作普通 IO 则**每次烧录前都需进入下载模式**。
输出通道（FAQ）：本板 Type-C 为原生 USB 直出，`printf` 可直接输出；
要 `Serial` 输出须使能 USB CDC On Boot 或 HWCDC 声明。

### 排座接口

- **1.27 mm 28PIN（2×14）排座**（J8），预留引出 GPIO 等功能脚。
- 引脚速查以引脚总表为准（普通 GPIO：GPIO0/1/3/6/7/9/12/13 等，另含 UART/I2C/EXIO/BAT_ADC 等网络）；
  逐针顺序以 V1 原理图 J8 为准，官网文字页未给逐针表，本文不臆造。

### 其他外设接口

- 喇叭接口 ×1（4 Ω 5 W，仅 BOX 版）；麦克风（单 MEMS 数字麦）；
- IPEX 1 代座子（可拆焊电阻切换外置天线）；充电电池接口、RTC 电池接口（见电源节）。

## 引脚总表（V1）

依据：官网总览「引脚差异」表 + V1 原理图总结表逐行坐标配对（2026-12-18 复核）。
空白行即原理图中的普通 `GPIOxx` 网络（无专用外设）。

| GPIO | V1 功能 | 备注 |
| --- | --- | --- |
| GPIO0 | BOOT 按键 | 下载模式脚 |
| GPIO1 | 普通 GPIO | 排座引出 |
| GPIO2 | MIC_WS | 数字麦字时钟 |
| GPIO3 | 普通 GPIO | 排座引出 |
| GPIO4 | TP_INT | 触摸中断 |
| GPIO5 | BL_PWM | 背光 PWM |
| GPIO6 | 普通 GPIO | 排座引出 |
| GPIO7 | 普通 GPIO | 排座引出 |
| GPIO8 | BAT_ADC | 电池检测（×3 分压）；作普通 IO 拆 0 Ω |
| GPIO9 | 普通 GPIO | 排座引出 |
| GPIO10 | SCL | I2C 时钟（官网差异表标 NC，实际见接口节说明） |
| GPIO11 | SDA | I2C 数据（官网差异表标 NC，实际见接口节说明） |
| GPIO12 | 普通 GPIO | 排座引出 |
| GPIO13 | 普通 GPIO | 排座引出 |
| GPIO14 | SD_SCK | SDMMC 时钟 |
| GPIO15 | MIC_SCK | 数字麦时钟 |
| GPIO16 | SD_D0 | SDMMC D0（1-bit） |
| GPIO17 | SD_CMD | SDMMC CMD |
| GPIO18 | LCD_TE | LCD TE |
| GPIO19 | USB D− | 作普通 IO 需进下载模式 |
| GPIO20 | USB D+ | 作普通 IO 需进下载模式 |
| GPIO21 | LCD_CS | QSPI 片选 |
| GPIO33–37 | 内部占用 | 原理图标 Internal occupancy（八线 PSRAM 数据等），勿用 |
| GPIO38 | I2S_LRCK | PCM5101 字时钟 |
| GPIO39 | MIC_SD | 数字麦数据 |
| GPIO40 | LCD_SCK | QSPI 时钟 |
| GPIO41 | LCD_SDA3 | QSPI 数据 3 |
| GPIO42 | LCD_SDA2 | QSPI 数据 2 |
| GPIO43 | UART_TXD | 接口表 TXD |
| GPIO44 | UART_RXD | 接口表 RXD |
| GPIO45 | LCD_SDA1 | QSPI 数据 1 |
| GPIO46 | LCD_SDA0 | QSPI 数据 0 |
| GPIO47 | I2S_DIN | PCM5101 数据输入 |
| GPIO48 | I2S_BCK | PCM5101 时钟 |

扩展 IO（TCA9554PWR，Extend_IO1–8）侧网络（原理图总结表扩展栏同行配对）：
LCD_RST、TP_RST、SD_D3、RTC_INT。
已核实的扩展位（本地 V1 官方 Demo 代码）：EXIO_PIN1 = TP_RST（Touch_CST816 复位脉冲）、
EXIO_PIN2 = LCD_RST（Display_ST77916 复位脉冲）、EXIO_PIN4 = SD_D3 使能（SD_Card 中 SD_D3_EN/DIS）。
另有触摸/音频的板内 I2C 网络（TP_SCL/TP_SDA、RTC_SCL/RTC_SDA）与 GPIO10/11 同行（见接口节）。

## 资源简介（官网编号清单，V1）

1. ESP32-S3R8 双核 @240 MHz；2. 16 MB Flash；3. TCA9554PWR GPIO 扩展；
4. PCF85063 RTC；5. 功放芯片 NS8002；6. 音频解码 PCM5101；7. 电池充电管理（ETA6098）；
8. MP1605GTF-Z 电源（3.3 V / 2 A）；9. 音量旋钮；10. Micro SD 卡槽；
11. IPEX 1 代座子（拆焊切换外天线）；12. 贴片陶瓷天线；13. 系统电池开关；
14. 喇叭接口（4 Ω 5 W，仅音箱版）；15. 麦克风（MEMS 单麦）；16. 系统电池接口 MX1.25 2PIN（3.7 V 锂电池，充放电）；
17. UART 接口；18. 电源指示灯；19. USB Type-C；
20. 充电指示灯（连接电池时充电亮、充满灭，未接电池状态不定）；
21. I2C 接口（内接芯片，仅允许外接 I2C，不可映射他用）；22. RTC 电池接口；
23. 1.27 mm 28PIN 排座；24. RESET 按键；25. BOOT 按键。

## 产品尺寸（官网尺寸图，单位 mm；图复用自 1.85 系列，丝印为 1.85C）

- 整机外径：**55.0 ± 0.1**（显示面同为 55.0 ± 0.1）；
- 显示区直径标注：45.68；
- PCB 相关定位尺寸（图示）：47.86、49.69、39.52、33.60、27.87、23.93、22.93、18.83、12.46、9.83、8.24、6.66。
- 结构图纸：官网「相关资料」页提供结构图纸 ZIP 下载（链接见下）。

## 官方资料链接（官网「相关资料」页）

硬件资料（权威来源，逐针以此为准）：

- V1 原理图：<https://www.waveshare.net/w/upload/2/25/ESP32-S3-Touch-LCD-1.85C--Schematic.pdf_.pdf>
- 结构图纸：<https://www.waveshare.net/w/upload/f/f4/ESP32-S3-Touch-LCD-1.85C-dimension.zip>

示例程序：

- V1 示例（ZIP）：<https://files.waveshare.net/wiki/ESP32-S3-Touch-LCD-1.85C/ESP32-S3-Touch-LCD-1.85C-Demo.zip>

技术手册：ESP32-S3 技术规格书/技术参考手册（乐鑫，中/英文）、
PCM5101 datasheet、PCF85063A、CST816S 手册与寄存器说明
（具体 URL 见官网相关资料页同名条目；
注意该页「PCM5101 datasheet」条目实际链接指向 PCF85063A.pdf，疑官网标注笔误）。

出厂固件（烧录地址 `0x00`）：

- <https://files.waveshare.net/firmware/files/13a8329e7479/ESP32-S3-Touch-LCD-1.85C_FactoryOnly_20250227.bin>

## 开发环境版本要求（官网 Arduino / ESP-IDF 页，V1）

| 项 | 要求 |
| --- | --- |
| Arduino-ESP32 核心（esp32 by Espressif） | 3.0.2 ≤ v ≤ 3.1.1 |
| LVGL | v8.3.10（离线库） |
| ESP32-audioI2S | v2.0.0 |
| ESP-IDF | ≥ V5.5.1（示例以 V5.5.2 示范） |

Arduino 分区：带语音识别模型选 `ESP SR 16M (3MB APP/7MB SPIFFS/2.9MB MODEL)`，
否则选 `16M Flash (3MB APP/9.9MB FATFS)` 或其他。LVGL 版本与驱动强绑定，混用易编译失败。

## 参考驱动位置（本地 V1 Demo 包）

本地根目录：`E:\Code\ESP32\ESP32-S3-Touch-LCD-1.85C-Demo\`。
Arduino 为 C++（`.cpp/.h`），ESP-IDF 为 C（`.c/.h`），覆盖面相同。

| 硬件 | Arduino（`Arduino\examples\LVGL_Arduino\`） | ESP-IDF（`ESP-IDF\ESP32-S3-Touch-LCD-1.85C-Test\main\`） |
| --- | --- | --- |
| LCD ST77916（QSPI） | `Display_ST77916.cpp/.h` + `esp_lcd_st77916.c/.h` | `LCD_Driver\ST77916.c/.h` + `LCD_Driver\esp_lcd_st77916\` |
| 背光 BL_PWM | 内含于 `Display_ST77916.cpp`（`Backlight_Init/Set_Backlight`，GPIO5） | 内含于 `LCD_Driver\ST77916.c` |
| 触摸 CST816 | `Touch_CST816.cpp/.h` | `Touch_Driver\CST816.c/.h` + `Touch_Driver\esp_lcd_touch\` |
| DAC PCM5101 | `Audio_PCM5101.cpp/.h`（依赖 `Arduino\libraries\ESP32-audioI2S-master`） | `Audio_Driver\PCM5101.c/.h` |
| 数字麦 ICS-43434 | `MIC_MSM.cpp/.h` | `MIC_Driver\MIC_Speech.c/.h` |
| RTC PCF85063 | `RTC_PCF85063.cpp/.h` | `PCF85063\PCF85063.c/.h` |
| IO 扩展 TCA9554 | `TCA9554PWR.cpp/.h` | `EXIO\TCA9554PWR.c/.h` |
| I2C 总线 | `I2C_Driver.cpp/.h` | `I2C_Driver\I2C_Driver.c/.h` |
| TF 卡 SDMMC | `SD_Card.cpp/.h` | `SD_Card\SD_MMC.c/.h` |
| 电池 ADC | `BAT_Driver.cpp/.h`（GPIO8） | `BAT_Driver\BAT_Driver.c/.h` |
| Wi-Fi/BLE 扫描 | `Wireless.cpp/.h` | `Wireless\Wireless.c/.h` |
| LVGL 移植层 | `LVGL_Driver.cpp/.h`（库 `Arduino\libraries\lvgl`） | `LVGL_Driver\LVGL_Driver.c/.h`（组件 `components\lvgl__lvgl`） |

无板级驱动（设计如此，无需驱动）：NS8002 功放（模拟，数字音量走 PCM5101）、MP1605/ETA6098（电阻设定）、
音量旋钮（模拟电位器直连功放，示例代码无 ADC 采样）、UART/USB/按键/LED/天线（芯片直连或 Arduino 核心）。
ST77916 规格书：Demo 包根目录 `ST_77916_SPEC_V1_0_20220830_47a08a8591.pdf`。

## 官网未注明项（本文不推测，须查原理图/手册/示例）

- 触摸 IC 坐标范围与寄存器细节（手册另见 CST816S）；
- ETA6098 充电电流设定值、系统电池推荐容量（FAQ：接口与电压对即可，容量自选）；
- 28PIN 排座逐针顺序、RTC_INT 在 TCA9554 上的确切位（LCD_RST/TP_RST/SD_D3 已确为 EXIO_PIN2/PIN1/PIN4，见引脚总表注）；
- 帧率（FAQ：与示例程序相关，无固定值）；整机功耗/续航数字官网未给。

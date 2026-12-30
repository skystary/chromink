# 源码来源与许可

[合并声明](THIRD_PARTY_NOTICES.txt) 仅适用于第三方组件。Chromink 自身尚未选定发布许可。算法源自 GPL-2.0-or-later 的 Color Trace，当前构建包含 GPL-3.0-or-later 的 libimagequant 和 LibreDWG。

| 组件 | 来源及用途 | 许可 |
|---|---|---|
| Potrace 轮廓 | Peter Selinger 的 Potrace 1.16；参考提交 886392d351417d6753aff61de08e294d1506e502，理解 C 算法后重写到 outline.rs，无 C ABI 或外部进程 | GPL-2.0-or-later |
| libimagequant | ImageOptim/libimagequant 4.5.0，9388d26902c53854c4f666dc3f07db6504b16924；纯 Rust，保留当前量化、映射和拟色模块，关闭 C ABI | GPL-3.0-or-later |
| Quantette | IanManske/quantette 0.6.0，0140c6abcc2262766bd2833fadedde1ac3358473；Oklab Wu 初始化及 SIMD 色彩转换。完整 Lloyd 在应用 lloyd.rs 实现；退役的小批量 K-means 及随机数依赖删除 | MIT / Apache-2.0 |
| Vecline | shunyagatha/Vecline，dcb2908a3c50e5276e5fd7e9d143f6fdd0d54bcd；理解 TypeScript 减色、区域轮廓、拟合、预处理及预设后用 Rust 重写。像素矩形、精确轮廓和自动几何对接应用减色结果；没有 Node、MCP、Office、其他导出或位图嵌入 | MIT |
| 图像 | image 0.25.10（png 0.18、gif 0.14、image-webp 0.2、zune-jpeg 0.5）、tiff 0.11.3；按文件内容识别格式，统一 RGBA 并应用 EXIF/TIFF 方向 | MIT / Apache-2.0 等，版本见 Cargo.lock |
| 新增格式 | ICO、OpenEXR、Radiance HDR（image 特性，浮点图以固定 ACES 曲线映射到 8 位）；JPEG XL（jxl-oxide 0.12.6）；AVIF（avif-parse 2.1 + rav1d 1.1，YUV 转换为应用代码）；PSD/PSB 合成图（应用自写）；DWG（uncad 0.18 + LibreDWG + iron-render-cad 0.16）；Apple 平台上系统能读的格式优先交给 ImageIO，上述库仅作后备 | MIT / Apache-2.0 / BSD / MPL-2.0 / GPL-3.0-or-later |
| JPEG 2000 | Hayro-jpeg2000 0.5.0；JP2 容器与 J2C 码流解码，CMYK/ICC 交由应用色彩模块转换 | Apache-2.0 OR MIT |
| JBIG2 | Hayro-jbig2 0.4.0；二值图像（含多页文件）解码，同时供 PDF 内嵌图像使用 | Apache-2.0 OR MIT |
| 色彩管理 | moxcms 0.8.1；内置 CGATS001Compat-v2-micro.icc（CC0 1.0，来源见 `color/assets/README.md`）用于 CMYK 到 sRGB | BSD-3-Clause OR Apache-2.0 / CC0 |
| PDF | Hayro-interpret 0.9.0、Hayro-syntax 0.9.0；vendor 增加图片解码接口，关闭字体/CMap 嵌入，仅提取实际绘制图片；色彩空间、函数与对象缓存已拆到 `chromink-color`，来源仍为 Hayro | MIT / Apache-2.0 |
| 预览 | tiny-skia 0.11.4、tiny-skia-path、应用原生场景渲染器（描摹预览不经 resvg） | BSD-3-Clause 等 |
| 缩放 | fast_image_resize 6.1；描摹以外的 RGBA 缩放（预览副本、缩略图、导出缩放），自定义核参考 ImageMagick/ImageToolbox 公式，运行时选择 AVX2/SSE4.1/NEON/SIMD128，与标量路径像素一致，预乘透明度插值 | MIT OR Apache-2.0 |
| 并行与色彩 | Rayon、palette 0.7.6，共享 CPU 工作池及色彩转换 | MIT / Apache-2.0 |
| 压缩与归档 | 只读不写。flate2 1.1.11（zlib-rs 后端）是唯一的 DEFLATE 实现，经 `chromink-codec` 的 `deflate` 模块统一调用；zip 9.6.1 只解析 ZIP 目录；rars 0.13 读取 RAR 1.3–7，sevenz-rust2 0.25 读取 7z（其 Deflate 也走同一 flate2）。成员在内存中解码，不解压到磁盘。png 0.18 内部仍自带 fdeflate/miniz_oxide | MIT / Apache-2.0 / Zlib 等 |
| GPU | wgpu 0.20、pollster，应用 WGSL、Rust SIMD 和少量 inline asm；macOS 使用 Metal、Windows 使用 DX12/Vulkan、Linux 使用 Vulkan，能力不足自动回退 CPU | MIT / Apache-2.0 |
| 桌面与对话框 | AppKit（objc2 0.6、objc2-app-kit 0.3、objc2-foundation 0.3）、Core Graphics（objc2-core-graphics 0.3）、Core Foundation（objc2-core-foundation 0.3）、rfd，原生窗口、绘制和文件对话框 | MIT / Apache-2.0 / Zlib |
| 实况照片 | macOS 使用 AVFoundation（objc2-av-foundation 0.3），Windows 使用 Media Foundation，静音播放同名 MOV | 系统框架；绑定 Zlib OR Apache-2.0 OR MIT |
| 文件关联 | macOS LaunchServices 与 `Info.plist` 文档类型，仅写入当前用户的默认打开方式 | 系统框架 |

声明范围为 macOS arm64 与 Windows x64 默认发布构建的普通依赖，以及直接引入的第三方代码。按 `Cargo.lock` 和两个目标的 `cargo tree -p chromink-ui -e normal,no-proc-macro --target <目标>` 核对，排除测试、构建工具和过程宏。多许可依赖只列所选条款，共用正文合并。上游源码自带的版权与修改记录保留在 `vendor/`。

更新依赖或功能后应复核声明。分发前仍需核对实际链接组件及源码提供方式，特别是 GPL 和 MPL 组件。构建脚本将合并声明复制到应用旁，分发时应一并提供。

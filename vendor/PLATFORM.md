# Apple 平台的编解码依赖

ImageIO 桥接源码位于 `core/platform/macos/`，随 `chromink-platform` 独立构建。

下列源码来自 Cargo.lock 原先锁定的 crates.io 版本。各目录保留上游许可。更新依赖时需保留以下修改并在 macOS 上的仓库根目录执行 `cargo tree -e normal --locked` 检查发布依赖。测试会另行启用生成样本所需的编码器。

- hayro-syntax 0.9.0 在 Apple 平台把 PDF 的 DCT 和 JPX 图像流交给 `chromink-platform` 的 ImageIO 接口。其他平台沿用上游过滤器。
- iron-render-cad 0.16.0 在 Apple 平台关闭 resvg 的栅格图片解码，改用 ImageIO 输出 DWG 预览 PNG。
- resvg 0.49.0 在 Apple 平台关闭 tiny-skia 的 PNG 功能，保留矢量绘制与字体支持。
- image-webp 0.2.4 仅取 src/encoder.rs 的非测试部分，用于无损 WebP 导出。解码走 ImageIO。

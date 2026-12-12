# 0.2.0 交付记录

配套游戏版本为 `2.0.0-pre.1`（34）。[安装包](../../dist/deltaforce-sync-0.2.0.abp) 和 [SHA-256](../../dist/deltaforce-sync-0.2.0.abp.sha256) 对应本版 [Release 构建清单](build.json)。构建目标为 `wasm32-wasip2`，宿主为 AstroBox API Level 4 / WASI 3。打包工具按清单收集 6 个文件，检查 WebAssembly Component 文件头和 ZIP 成员及 CRC。

## 验证范围

开发过程中有一轮 58 项主机测试通过，覆盖模型、布局、界面和[跨端协议回放](../../tests/sync.rs)。回放使用[固定时钟下游戏生成的样本](../../tests/fixtures/vela-v1.json)，包括两个模式、缺少新指标的旧战绩、分片、缓存及离线备份。最终收尾修改后仅完成发布构建，未重跑测试。

本版尚未在真实手表和 AstroBox 之间验证自动拉起、权限提示、分片通信、熄屏断线或系统保存窗口。

## 历史记录

[0.1.0 演示版报告](0.1.0.md)及其[旧构建清单](build-0.1.0.json)单独保留。本目录中的历史截图、视口文件、`component.wit`、`tests.json`、`tests.txt` 和导出的演示 JSON 均来自 0.1.0。

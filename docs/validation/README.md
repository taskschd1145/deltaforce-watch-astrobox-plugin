# 0.3.0 交付记录

对应游戏 `2.0.0-pre.2`（35）。[安装包](../../dist/deltaforce-sync-0.3.0.abp) 和 [SHA-256](../../dist/deltaforce-sync-0.3.0.abp.sha256) 对应本版 [Release 构建清单](build.json)。目标为 `wasm32-wasip2`，宿主为 AstroBox API Level 4 / WASI 3。打包脚本检查 WebAssembly Component 文件头、ZIP 成员和 CRC。

本次仅完成发布构建，未运行测试套件或真机联调。完整存档、快照物资恢复、回退和批量出售均为新增功能。导入前建议保留原存档文件。

## 历史记录

[0.1.0 演示版报告](0.1.0.md)及其[旧构建清单](build-0.1.0.json)单独保留。本目录中的历史截图、视口文件、`component.wit`、`tests.json`、`tests.txt` 和导出的演示 JSON 均来自 0.1.0。

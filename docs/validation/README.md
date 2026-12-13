# 1.0.0 交付记录

当前配套游戏为 `2.0.0`（50），最低兼容游戏版本为 `2.0.0-pre.1`（34）。[1.0.0 安装包](../../dist/deltaforce-sync-1.0.0.abp) 和 [SHA-256](../../dist/deltaforce-sync-1.0.0.abp.sha256) 对应当前 [Release 构建清单](build.json)。目标为 `wasm32-wasip2`，宿主为 AstroBox API Level 4 / WASI 3。

保留 [0.3.1 安装包](../../dist/deltaforce-sync-0.3.1.abp)、[0.3.1 构建清单](build-0.3.1.json) 及 [0.3.0 构建清单](build-0.3.0.json)。

本次完成发布构建和包体校验，未运行测试套件或真机联调。窄屏使用宿主滚动区和单独的导航行。若宿主将滚动区视作普通容器，导航会跟在正文末尾。

## 历史记录

[0.1.0 演示版报告](0.1.0.md)及其[旧构建清单](build-0.1.0.json)单独保留。本目录中的历史截图、视口文件、`component.wit`、`tests.json`、`tests.txt` 和导出的演示 JSON 均来自 0.1.0。

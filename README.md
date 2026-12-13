# 三角洲行动同步器

**AstroBox API Level 4 / WASI 3 · Rust · 1.0.0 · MIT**

为“三角洲行动 Vela 手表版”提供战绩同步、离线快照、存档迁移与批量出售。当前配套游戏为 `2.0.0`（versionCode 50），兼容最低要求为 `2.0.0-pre.1`（versionCode 34）。插件连接 AstroBox 当前已连接的设备，尝试自动打开 `pages/sync`，然后通过 Interconnect 读取真实存档。

[下载 1.0.0 安装包](dist/deltaforce-sync-1.0.0.abp) · [SHA-256](dist/deltaforce-sync-1.0.0.abp.sha256) · [配套手表游戏](https://github.com/taskschd1145/deltaforce-watch-vela/releases/tag/v2.0.0)

1.0.0 将手机和窄窗口的连接状态、设备选择和页面内容放进同一个滚动区。战绩、特勤处和设置三项导航独占底部一行。宽窗口保留左侧导航。

## 功能范围

- 同步玩家等级、经验、资金、成功撤离次数、烽火地带分难度 K/D、仓库物资、耐久、锁定状态、仓库容量和训练中心。
- 同步烽火地带与全面战场历史，默认每种模式保留 100 局。新对局提供开局时间、累计实际承伤和结束总生命，旧记录缺失字段显示「未记录」。
- 首次同步读取战绩和详情。点开有日志的对局时自动加载第一页，之后按页读取，已缓存的页面可离线查看。
- 每台设备独立保存最近快照，支持手动备份、预览、删除和 JSON 导出。可在设置中开启自动备份，每次启动后每台设备首次同步成功时创建一次。默认关闭，备份默认保留 5 份，可调整为 1 至 50 份。
- 旧版 0.1.0 演示备份不参与真实数据，仍可从设置页导出。

## 连接步骤

1. 在 AstroBox 里导入 ABP 并确认手表已连接。插件需要设备列表、第三方应用、接收和发送 Interconnect 消息的权限。
2. 打开插件，选择在线设备并点击「连接游戏」。插件会先检查游戏安装和版本，再尝试打开手表的「系统 → 同步器」。手表页面打开后直接握手，无需确认。如果自动跳转失败，按提示手动打开该页面即可。
3. 保持同步器页面亮屏直到完成。完成后可以点「立即同步」更新，或点「断开连接」结束游戏会话。AstroBox 的设备连接会保留。离线时选择对应设备即可浏览其最近快照。

## 导入游戏存档

完整存档和出售需要手表游戏 **2.0.0-pre.2（35）**。旧版 `pre.1` 仍支持普通同步。

1. 连接来源手表，进入「设置 → 手表存档 → 导出完整存档」。保存 `deltaforce-save-*.json`，完整导出会读取已保存的对局日志，可能需要较长时间。
2. 连接目标手表，点击「导入到手表」选择该文件。核对目标设备和将要导入的内容，点击「继续到手表确认」。
3. 在手表上确认执行。游戏验证通过后切换存档，插件自动重新读取。可用「回退存档」切回上一次切换前的整套数据。

真实快照与 `deltaforce-sync-vela-*.json` 只支持导入仓库、资金和设施。也可在本地备份上点击「将物资导入手表」。此操作重置配装选择，保留目标设备的保险箱、卡包、对局进度和历史。请先结束出战。旧演示数据禁止导入。

## 批量出售

连接后进入「特勤处 → 库存」。可跨页勾选、输入数量、全选本页或全选筛选结果。全选会选中对应范围的全部数量，自动跳过已锁定物资。点「核对售价和明细」查看手表按耐久计算的逐项价格和到账总额。核对后在插件继续，并在手表上确认。整批物资一次结算，无法单独撤销。确认后连接中断时，请先重新同步核对库存和余额。

## 协议与安全边界

普通连接和预览只读。导入、回退和出售须在手表确认。游戏页面负责读取已提交存档。遇到存档待恢复、历史索引损坏或传输期间档案变化，同步中止，保留此前的完整快照。设备地址经规范化后以 SHA-256 作为本机目录名，导出的 JSON 包含设备名称、玩家和库存信息。请妥善保管。

[通信与数据映射](docs/architecture.md)介绍分片、断线和快照更新。[备份格式](docs/backup-format.md)说明文件结构及校验方式。每台设备的当前数据文件包含快照和备份，合计上限为 16 MiB。超出限制时本次保存失败，先导出重要备份，再清理备份或减少保留份数。

## 开发

需要 Rust **1.100.0**、WASI p2 编译目标（V4 宿主同时提供 p2 标准库接口）、Python 3 和 Node.js。Windows 构建还需要 MSVC Build Tools 与 Windows SDK。

```text
rustup target add wasm32-wasip2
node scripts/cargo.mjs test --all-targets
node scripts/cargo.mjs check --target wasm32-wasip2 --lib
python scripts/build_dist.py --release --package
```

[工具链配置](rust-toolchain.toml)固定编译器版本；[依赖锁文件](Cargo.lock)固定依赖；[WIT 来源记录](wit/PROVENANCE.md)固定公开接口快照。构建脚本使用已有的系统 Cargo，或优先使用项目 `.tools` 中的隔离工具链，并把编译临时文件放在项目工具目录。

[构建与打包脚本](scripts/build_dist.py)只将清单声明的文件加入产物与 `.abp`。发布清单始终为 `api_level: 4`、`wasi_version: 3`，入口是 WebAssembly Component。

## 开发结构

| 模块 | 职责 |
| --- | --- |
| [contracts](src/contracts.rs) | 产品模型与状态契约 |
| [transfer](src/transfer.rs) | 完整存档、快照物资恢复、批量出售和操作预览 |
| [sync](src/sync.rs) | 设备选择、通信协议、分片重组和独立存储 |
| [state](src/state.rs) | 导航、筛选、连接与备份状态转换 |
| [store](src/store.rs) | 本地严格校验与上一有效版本保留 |
| [export](src/export.rs) | JSON 导出、确定性序列化及 SHA-256 校验 |
| [view](src/view.rs) / [ui](src/ui.rs) | 纯 UI 树与四页响应式呈现 |
| [runtime](src/runtime.rs) | AstroBox V4 生命周期、UI 适配和文件保存 |
| [跨端回放](tests/sync.rs) / [模型](tests/core.rs) / [界面](tests/ui.rs) | 协议、快照、交互和布局 |

## 分发与协作

- 插件代码和产物提交到本仓库，代码变更通过分支 PR 交付，合并由维护者决定。
- 作者源索引 [index.txt](index.txt) 指向 `dist`。官方登记的准备步骤见 [发布说明](docs/publishing.md)。
- 构建信息与验证范围见 [交付记录](docs/validation/README.md)。

## 许可与致谢

新代码采用 [MIT](LICENSE)。WIT、依赖及参考资料的署名与许可记录见 [第三方声明](THIRD_PARTY_NOTICES.md)。

原游戏参考：https://github.com/taskschd1145/deltaforce-watch-vela

AstroBox 插件文档：https://abox.run/docs/plugin-development/v4

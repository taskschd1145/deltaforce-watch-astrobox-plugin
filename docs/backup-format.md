# 本地备份与 JSON 导出

在插件设置中选择一份本地备份并点击「导出」。系统保存窗口会建议使用 `deltaforce-sync-vela-日期-时间-短编号.json`，时间采用 UTC。手动备份在离线时也可创建。预览不会替换最近快照。删除备份或缩减保留数量不会影响已导出的文件。插件没有导入或向手表恢复存档的功能。

## 版本与字段

| 字段 | 内容 |
| --- | --- |
| `format` | `deltaforce-sync-backup` |
| `formatVersion`、`pluginVersion` | 设备备份为 `2` 和 `0.2.0`，旧演示备份沿用 `1` 和 `0.1.0` |
| `exportedAt` | 带毫秒的 RFC3339 UTC 时间 |
| `backup.id`、`backup.createdAt` | 备份编号及创建时间，后者为 Unix 毫秒 |
| `backup.source` | 真实设备为 `vela`，旧版演示为 `mock` |
| `backup.sourceGameVersion`、`backup.deviceName` | 来源游戏版本与设备名称 |
| `backup.snapshot` | [完整快照](../src/contracts.rs)，包括玩家、库存、设施、双模式战绩、已缓存的日志页和快照采集时间 |
| `integrity.algorithm`、`integrity.digest` | `sha256` 和 64 位小写十六进制摘要 |

`logCount` 是该局保存的总行数。`logs` 只包含创建备份时已缓存的页面，键是从 0 开始的页号。没有缓存时可省略。旧战绩缺失的开局时间和生命统计不会用推算值填充。真实快照不采集分部位伤势，旧演示导出保留原结构以便兼容。

## 完整性

[导出模块](../src/export.rs)移除根对象中的 `integrity` 字段，递归按键排序对象，保留数组顺序，再编码为无 BOM、无额外空白或换行的紧凑 UTF-8 JSON。SHA-256 覆盖这组字节。最终导出文件为带缩进的 UTF-8 JSON，展示空白不参与计算。验证器检查重复键、字段形状、来源、版本、时间、数值范围及摘要。请用支持完整整数精度的解析器处理文件。

插件通过 V4 `dialog.save-file-start` 打开系统保存窗口，按 64 KiB 写入并完成保存。写入失败时会中止保存会话。单份导出文件上限为 16 MiB。备份含设备名称、档案、物资及可能存在的日志，分享前请检查内容。摘要能发现文件内容变化，无法证明发送者身份。

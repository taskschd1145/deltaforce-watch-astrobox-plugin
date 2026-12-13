# AstroBox 和 Vela 之间的同步与存档迁移

配套游戏为 [deltaforce-watch-vela](https://github.com/taskschd1145/deltaforce-watch-vela) `2.0.0-pre.1` 及兼容后续版本。插件使用 [AstroBox V4](https://abox.run/docs/plugin-development/v4) 和仓库锁定的 [WIT](../wit/PROVENANCE.md)。

## 连接

[宿主适配器](../src/runtime.rs)在显示面板、刷新和设备变化时调用 `device.get-connected-device-list`。只有一台在线设备时自动选择，多台时由用户选择。`DeviceAction` 和列表刷新用于反映设备离线状态。

点击「连接游戏」后，插件通过 `thirdpartyapp.get-thirdparty-app-list` 查找 `com.taskschd.dfwatch`。已知版本低于 34 或列表确认未安装时提示升级或安装。先用 `register.register-interconnect-recv` 订阅所选地址和包名，再用 `thirdpartyapp.launch-qa` 请求打开 `pages/sync`。如果应用列表读取或页面启动失败，仍可手动打开「系统 → 同步器」并等待握手。建立连接无需在手表确认。

插件通过 `interconnect.send-qaic-message` 发送 JSON。接收端兼容原始消息和带 `addr`、`pkgName`、`payloadText` 或 `payload` 的宿主事件。若有来源字段，地址和包名必须匹配。切换设备、取消、超时或断线会废弃当前会话，异步返回通过连接代号隔离。断开按钮只结束插件与游戏的会话。

## 协议 v1

[Link](../src/sync.rs) 串行请求，`v` 是版本，`s` 是会话号，`n` 是从 1 开始的请求序号，`part` 是从 0 开始的分片号。`op` 指定操作。示例为首次请求。

```json
{"v":1,"s":"test-1234","n":1,"part":0,"op":"hello","offset":0,"id":""}
```

| 操作 | 返回内容 |
| --- | --- |
| `hello` | 游戏版本、玩家、设施、库存条数和战绩条数 |
| `items` | 从 `offset` 开始的至多 8 条库存 |
| `matches` | 从 `offset` 开始的至多 4 局详情，含物资与日志行数 |
| `end` | 确认档案未变化，允许提交完整快照 |
| `log` | `id` 对应对局的第 `offset` 页日志，每页至多 24 行 |
| `ping` / `bye` | 保活或结束本次会话 |

每片响应带 `v`、`s`、`n`、`part`、`data`、`hash`、`more`、`error`，序列化后不超过 1024 个 UTF-8 字节。`hash` 对 `data` 字符串的 UTF-16 码元计算 32 位 FNV-1a。客户端对同一请求递增 `part`，按顺序拼接后才解析 JSON。重复请求可重发当前片。5 秒未收到有效响应就重试，最多 3 次。空闲 10 秒后请求保活。手表页面隐藏或销毁会释放监听并尝试发送 `n=0` 断开通知。校验和只用于发现传输错误。

## 数据来源

| 游戏字段 | 插件含义 |
| --- | --- |
| `profile.player_level`、`experience`、`funds`、`completed_runs` | 等级、本级经验、余额、烽火地带成功撤离次数 |
| `lifetime_kd` | 常规、机密、绝密三个难度各自的击败与死亡 |
| `stash`、`gear_condition.stash`、`locked_ids` | 库存、逐件耐久、锁定。单价来自当前图鉴，历史货值取归档值 |
| `warehouse_level`、`training_level` | 仓库等级和容量、训练中心等级和体力消耗减免 |
| `match-history` 和 `battle-history` | 独立索引与详情，编号按模式加 `o.` 或 `b.` 前缀并转义。两种模式默认各保留 100 局 |
| `metrics` | 新对局的开局时间、累计生命损失和结束总生命。没有记录时字段为空，结算时间单独标明 |
| `log_index` | 日志总行数。首次打开详情时取第一页，随后按需读取。已清理的日志不再沿用旧缓存 |

设备数据写入 `data/<设备地址摘要>/data/state.json`。设备地址会去除首尾空白、统一分隔符和大小写，再取 SHA-256。当前状态包含最近快照、设置和备份。写入前校验模型，使用临时文件与原子替换并保留上一有效版本。独立备份保留创建时已缓存的日志。旧版 `data/state.json` 中的演示备份只供导出。普通同步保持只读。

[跨端样本](../tests/fixtures/vela-v1.json)来自游戏仓库的 `scripts/sync-fixture.cjs`，使用内存存档和固定时钟。协议变更时可从游戏目录通过 `node scripts/sync-fixture.cjs > ../deltaforce-watch-astrobox-plugin/tests/fixtures/vela-v1.json` 更新样本。[回放代码](../tests/sync.rs)逐条比对插件产生的请求，并处理相应的游戏响应。

## 手表存档与出售扩展

游戏 `2.0.0-pre.2` 的握手额外提供 `transfers=1` 和 `canUndo`。缺少扩展时仅显示原有同步能力。[状态机](../src/transfer.rs)复用同一条串行连接，扩展命令在初始同步完成后才可发起。

- `save-list` 和 `save-read` 只读取当前已提交的数据与引用的文件。完成后通过宿主保存对话框导出 JSON。
- `prepare` 指定完整导入、资产恢复、回退或批量出售。`upload` 以文件序号、片号、分片校验和和整文件校验和顺序传输。重复请求重发上次答复，避免重复写入。
- `review` 生成 2 分钟有效的操作预览。`dismiss` 取消，`apply` 携带本次预览标识，请求手表确认。未确认、断开、超时或原存档在提交前发生变化时不执行操作。手表确认窗口为 60 秒。
- 完整导入使用独立暂存目录，通过游戏自己的进度校验和历史引用检查后才切换。导入会保留上一次切换前的存档。回退是整套切换。
- 出售只发送当前库存行号与数量。手表按当前仓库、锁定状态和所选件的实际耐久核价，提交前重新比对原始档案和报价。整批扣除与资金增加通过同一次仓库保存完成。
- 收到提交成功答复后插件重新握手，读取最新快照。若确认后答复丢失，需重新连接核对交易结果。

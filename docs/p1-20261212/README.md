# PhoneBox · P1 整改验收

[图表及测量结果](report.html) · [PDF](PhoneBox-P1.pdf) · [逐项检查](checks.json) · [接口契约](contracts.json) · [原审核](../audit-20261212/report.html) · [P0 复测](../p0-20261212/report.html)

## 结论

- 主测首次有效 CPU 的 P95 从 2.003 秒降至 1.057 秒。新版 30 次独立订阅都在 1.2 秒内拿到数据。首条状态的中位时间从 60.56 毫秒降至 2.22 毫秒。
- 空闲中断唤醒从每秒 17.12 次降到 9.82 次，活跃 CPU 从 0.926% 降到 0.820%。活跃 RSS 增加 0.116 MiB。状态接口 P95 降至 1.442 毫秒，但混合轮询与串行突发 P95 分别上升 0.163 和 0.268 毫秒。
- 主测活跃功率从 5.89 升至 7.36 mW。补测 60 秒均值从 6.32 降至 5.97 mW，最后 55 秒从 5.40 降至 5.03 mW。两组方向不一致，无法推断续航收益。下一步建议优先追踪连接初期耗能、突发延迟和推送长时间稳定性。

## 变更范围

| 原报告 P1 | 改动 | 主要证据 |
|---|---|---|
| 首条有效 CPU 数据 | 采样器保留按需休眠。订阅者先登记通知，第一次真实差分完成后立刻发出状态帧。等待期间只附上可直接读取的内存和运行时间。工作流读取不再阻塞状态推送。 | [原始首帧与负载](raw.json) |
| WorkBuddy 与 Hermes 缺项 | 通过共享的工作帧生成逻辑补齐启用时的会话、用量、进度、改动、Hermes 会话和办公室数据。标题、步骤、用量、会话各自受开关约束。开关变化使缓存失效。 | [平台及场景清单](../../rust/contracts/macos.json) · [真实进程测试](../../rust/test-contracts.py) |
| 应用切换风险 | 先核对包、可执行文件、架构和签名，在同卷暂存并验证，保留首次备份。按可执行文件路径确认目标 PID，等待退出，使用 macOS 原子目录交换。 | [切换程序](../../rust/cutover.py) · [故障测试](../../rust/test-cutover.py) |
| Rust 质量检查不全 | 对 12 个清单执行格式检查、严格 Clippy 和锁定依赖单测。构建流程增加契约、回滚测试、首帧预算与产物留存，Dependabot 增加 Cargo。 | [工作流](../../.github/workflows/build.yml) · [依赖计划](../../.github/dependabot.yml) |
| 回放与基准版本不明 | 新增必需合成样本。基准记录当前提交、源码清单、构建工具、二进制 SHA-256、响应完整性和分位数。异常工作负载终止并保留诊断数据。 | [源码哈希](source-hashes.json) · [汇总](summary.json) |
| 启动时误报就绪 | 本机端口先绑定。USB 和 Wi-Fi 独立建立 TLS 监听，状态显示在菜单和 `/api/info`。检查生成令牌所需的临时文件写入和重命名，无法保存时拒绝报告就绪。 | [状态模型](../../rust/app/src/listeners.rs) · [启动验收](contracts.json) |

## P0 复测后追加的两项检查

- 状态请求的 CoreAudio 设备查询移到后台并限制刷新频率，系统采样复用只读配置快照。报告将每轮首个状态请求与所有状态请求的 P95 分列。
- 控制面板未运行电台、睡眠计时器或待确认电源操作时停止周期轮询，出现任务后唤醒。保留对真实 CPU 差分的等待。以主进程的 CPU、唤醒和能量计数各自判断变化。

## 复测

在 macOS Apple silicon、已安装 Xcode 命令行工具和 Rust 的独立副本中运行。打包会改写当前副本的 `rust/dist/`，不会向应用程序目录安装。

```bash
set -e
export PHONEBOX_NO_MENU_BAR=1 ANDROID_ADB_SERVER_PORT=1
for manifest in rust/app/Cargo.toml rust/pb-*/Cargo.toml
do
  cargo fmt --manifest-path "$manifest" --check
  cargo clippy --locked --manifest-path "$manifest" --all-targets -- -D warnings
  cargo test --locked --manifest-path "$manifest"
done
rust/package-macos.sh
python3 -B rust/test-installer.py rust/dist/publish/PhoneBoxAgent --dist rust/dist
python3 -B rust/test-cutover.py
python3 -B rust/test-contracts.py rust/dist/publish/PhoneBoxAgent --samples 30 --out contracts.json
python3 -B tools/test-unix-installer.py --bash /bin/bash
python3 -B tools/check-release.py
```

以两份独立的 Release 二进制复测。先将 BASE 和 NEW 指向整改前与整改后的程序，OUT 指向新的结果目录。

```bash
caffeinate -i python3 -B rust/bench-compare.py "$BASE" "$NEW" "$OUT"
caffeinate -i python3 -B docs/p1-20261212/steady.py "$BASE" "$NEW" "$OUT"
```

每版启动 5 次。另在接口就绪后等待 1 秒才开始订阅，基线 5 次，新版 30 次，每次使用新的临时 HOME、端口与进程。首条状态和首个有效 CPU 分开计时。负载顺序为前、后、后、前，预热 5 秒，空闲 20 秒，保持 SSE 并轮询 30 秒，串行突发 300 次，结束后观察 5 秒。首个状态请求允许尚无 CPU 数值，后续状态请求要求 CPU 数值。HTTP 统计按两轮成功请求合并后使用最近秩分位数，资源为两次独立运行的均值。功率取 macOS 对 Agent 主进程的能量计数差除以时间，单位为 mW。

补测按后、前、前、后顺序运行，每轮重启进程并预热 5 秒，持续推送和轮询 60 秒。分别记录完整 60 秒和去掉最初 5 秒后的结果。每轮请求 240 次，补测和主测分开汇总。详见 [补测原始数据](steady.json)。功率读数受调度、负载和采样窗口影响。

补测中 P0 一次运行自第 18 秒起出现一次 HTTP 超时和 SSE 读超时，下一条状态请求耗时 2,863.85 毫秒。中断期间进程的 CPU 时间停滞，尚无法确定原因。脚本以非零状态退出并保留 [失败轮次](steady-interrupted.json)。重跑从首个失败轮次开始，复用该文件的第一轮 P1 完整测量，合并时不重复计数。完整轮次统计不包含该次中断。为复现续跑，可在补测命令末尾追加中断记录路径，两个二进制哈希须匹配。

对存档结果执行 `python3 -B docs/p1-20261212/verify.py` 可以重新计算分位数、资源均值、响应数量并检查版本关联。命令末尾可带上 P0、P1 的可执行文件路径以验证本地副本。核对的是本次归档，另行运行得到的结果应保存在不同目录。

## 验收说明

- [首次契约复测](contracts-initial.json) 保留修正端口测试后的 6 项用例和 30 次首帧结果。[最终契约复测](contracts.json) 新增独立开关组合，验证只开办公室、只开会话、只开用量或只开进度。旧用例占用回环地址，macOS 允许同时绑定所有地址。现在测试使用与应用一致的 IPv4 通配地址。
- 签名和交换测试还在临时目录使用本次打包的应用连续安装两次、回滚一次并验证签名。故障注入覆盖磁盘不足、复制失败、签名拒绝、终止超时和回滚中断。未在真实安装目录执行。
- CI 的发布流程已复用构建流程。Rust 代码包含全库格式化差异，另有 Clippy 清理和 macOS 系统 SQLite 依赖。历史录制目录可以缺失，关键合成契约和首帧预算必须通过。
- 打包过程中本机 rust-objcopy 报缺少 libLLVM.dylib，打包脚本另行执行系统 /usr/bin/strip。临时签名、应用包校验、DMG 挂载、真实进程冒烟和两份压缩产物的 SHA-256 校验均通过。产物放在 `rust/dist/p1-20261212/`，保留原有构建。

## 范围说明

- 本次更新沿用应用版本 0.11.0。P0 使用上次保留的构建，P1 使用构建时本地工作副本。对比两份二进制内的 gzip 内容，127 份不同内容中 126 份完全相同。P1 包含已有的面板脚本 [cq-units.js 差异](asset-comparison.json)，未改动该源文件。本次本机 API 与推送负载不请求或执行该脚本。基线提交与工作副本改动用二进制和文件哈希进一步区分。源码清单包含构建时的面板资源哈希，未把其他平台的改动纳入此次整改。
- Rust 版仅解析最近 3 小时内 WorkBuddy 记录末尾的 512 KiB，过长的单行可能缺失。状态文件优先使用工作目录名。Hermes 使用现有 SQLite 表结构只读查询，不迁移数据库。存在字段差异的第三方版本需另行核对。
- 合成样本覆盖当前列出的关键功能，旧的本机录制样本仍是补充检查。此次不沿用历史 251 项回放的通过率。未使用真实会话或个人聊天记录生成样本。
- 使用本机临时签名和独立副本。工作流在本地执行对应检查，未触发远程 CI、正式签名、发布或安装。没有进行真实手机配对、整机放电、长时间驻留或多面板压力测试。

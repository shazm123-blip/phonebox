# PhoneBox · 2026-12-12 工程审查

阅读 [PDF](PhoneBox-Audit.pdf) 或 [自适应网页](report.html)。两者使用相同数据。表内相对变化按原版作分母，采用未四舍五入的数值。

## 数据范围

- `raw.json` 和 `summary.json` 为主对照。每版各 5 次新进程启动、2 次独立负载。第二段 Rust 采样迟到约 0.93 秒，第二段 .NET 遇到系统时间跳变，两段均以完整复测替代，并记录 wall_seconds。主对照有效顺序为 .NET、Rust、.NET、Rust。
- `parallel.json` 和 `parallel-summary.json` 为较早的对照，当时本机还有构建或测试任务。请分开看，避免把不同样本直接平均。
- `frames.json` 记录每次首条 state 与 pc.cpu 非空时刻、测试用配置和备份的文件模式。仿真设置使用虚构令牌。文件模式顺序为主文件、备份。
- `live.json` 为安装在本机的菜单栏 App 主进程单独采样，未主动操作该进程。应用包内可执行文件 SHA-256 为 `ab887164789db44dc994f6964ac64dcce297a4413ffacd0c24aa09a215849292`，与本地 rust/dist/PhoneBox.app 内可执行文件一致。
- `cli.json` 中 read、save、invalid 是两元数组，第一项是退出码，第二项是目录是否以 /PhoneBox/app 结尾。saved 为保存动作结束后重新读取的端口。
- `gates.json` 列明逐包测试、格式和 Clippy 结果，另附 Android Lint 类别。首轮只有 9 个包能用当时的锁文件直接运行测试。工作区同步更新测试与锁文件后，已在临时副本复核发生变化的 5 个包，报告以复核结果为准。
- 原始记录只保留字段名、大小、状态、计数和时间，不保存业务响应正文。复测与首轮均为本机 HTTP、单连接 SSE 加串行请求，不代表联网配对、真实手机、屏幕或整机的耗电。未核查线上审批及保护设置。

## 复测

在 macOS arm64 下使用 Python 3.10 以上及 Xcode 命令行工具。将原版 926c12b0 置于独立目录，在其根目录使用 .NET 10.0.405 构建。

```sh
dotnet publish agent/PhoneBox.Agent -c Release -f net10.0 -r osx-arm64 --self-contained true -p:PublishSingleFile=true -o out
```

Rust 对照使用 34573d04 运行逻辑及审核时的工作区 Web 资源。旧版面板资源会影响二进制哈希。生成独立副本后按下列命令操作，避免覆盖已有应用。

```sh
cargo build --release --locked --offline --manifest-path rust/app/Cargo.toml
cp rust/app/target/release/phoneboxagent ./PhoneBoxAgent
/usr/bin/strip ./PhoneBoxAgent
codesign --force --sign - --identifier net.oxog.phonebox.agent ./PhoneBoxAgent
```

把脚本与 meter.c 复制到空目录，NET 和 RUST 指向两份独立可执行文件的绝对路径。用该空目录执行以下命令。summarize.py 还会读取同目录的 live.json，请保留此单独观测文件。脚本只针对临时目录启动的进程。建议在无真实设备接入的测试机运行，保持电脑唤醒并停止其他构建。进程会按自身默认配置运行后台任务，未禁用网络。

```sh
python3 measure.py "$NET" "$RUST" raw.json
python3 first_frame.py "$NET" "$RUST" frames.json
python3 check_cli.py "$NET" "$RUST"
python3 summarize.py
```

逐包验收应从仓库根目录运行，cargo fmt 使用 --check，不自动格式化。

```sh
for manifest in rust/app/Cargo.toml rust/pb-*/Cargo.toml
do
  cargo test --locked --offline --manifest-path "$manifest"
  cargo fmt --manifest-path "$manifest" --check
  cargo clippy --locked --offline --manifest-path "$manifest" --all-targets -- -D warnings
done
```

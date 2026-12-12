# PhoneBox · macOS Rust Agent 三项 P0 整改

[PDF 报告](PhoneBox-P0.pdf) · [图表报告](report.html) · [验收记录](checks.json) · [原审查](../audit-20261212/report.html)

## 变更及适用范围

1. 安装器使用 `~/Library/Application Support/PhoneBox/app`。由 `--print-install-dir` 进入安装器模式，支持 `--write-port`、`--wanted-port`、`--save-port` 和 `--write-ignored-usb`。写入端口复用配置事务，保留备份，拒绝覆盖损坏的 JSON、拒绝浏览器禁用端口和 Wi-Fi 冲突。仅读取端口时不修改配置文件的权限。
2. 服务启动前对配置和 `.bak` 检查普通文件类型，并通过文件描述符收紧为 0600。链接或无法保护的文件会让启动停止，错误写到标准错误。既有凭据不重写，缺失的令牌按现有逻辑补齐。测试使用虚构凭据。
3. Apple silicon 的 Rust 包单独命名，版本与 `PhoneBox.Agent.csproj` 一致。默认仓库选用本项目 origin 对应的 `shazm123-blip/phonebox`。历史值 `ersinkoc/phonebox` 视作旧默认值，在内存中迁移。其他自定义仓库保留。此规则无法区分用户特意填写的同名旧默认值。

## 发布和回滚

| 用途 | 资产或入口 |
|---|---|
| Rust 图形应用及自动更新 | `PhoneBoxRust-<版本>-osx-arm64.dmg` |
| Rust 命令行安装 | `PhoneBoxAgentRust-<版本>-osx-arm64.zip`，通过 `setup.sh --rust` 显式选择 |
| .NET 原渠道 | 原有 `PhoneBox-…dmg`、`PhoneBoxAgent-…zip` 和无 `--rust` 的安装入口 |
| 校验 | 同一个标签下的 `SHA256SUMS-<版本>.txt`，本地产物清单只列 Rust 两个文件 |

Rust 图形应用仅接受更高版本的同渠道镜像。缺包、错平台、校验项缺失或重复时不安装。本次渠道隔离针对 Mac 端，配对界面静态 Android APK 二维码仍指向上游。命令行版通过重新运行带 `--rust` 的安装器更新。自动替换最终一步失败会尝试把旧应用移回，恢复失败则报告备份位置。回滚测试用临时文件夹模拟替换失败，未替换或终止用户应用。

需要人工回滚时，先退出正在使用的应用，备份当前配置及其 `.bak`，核实旧包的来源、版本、签名与校验和。若之前用 `rust/cutover.sh` 切换并确认其备份是目标版本，可用该脚本的 `rollback-app` 恢复。其他安装方式从已验证的原渠道重新安装所需版本，命令行的 `--version` 可指定版本。旧版 Rust 不具备本次权限修复，回滚后应复核文件模式。自动替换不会保留永久回滚副本。

本轮验证包单独存于 `rust/dist/p0-20261212/`，未替换原有 `rust/dist/PhoneBox.app`。本地采用临时签名，无正式发布或线上升级。发布前需按仓库流程使用未占用的新版本、正式签名和完整工作流。当前构建沿用 0.11.0，同版本不会触发自动升级。

## 验证步骤

建议使用独立工作副本，在 macOS arm64 上运行。打包命令会更新当前副本的 `rust/dist`。编译前可通过 `CARGO_TARGET_DIR` 指定同一个构建缓存。

```sh
set -e
export PHONEBOX_NO_MENU_BAR=1 ANDROID_ADB_SERVER_PORT=1
for manifest in rust/app/Cargo.toml rust/pb-*/Cargo.toml
do
  cargo test --locked --manifest-path "$manifest"
done
rust/package-macos.sh
python3 rust/test-installer.py rust/dist/publish/PhoneBoxAgent --dist rust/dist
python3 tools/test-unix-installer.py --bash /bin/bash
python3 tools/check-release.py
```

持续集成的 build 工作流增加上述 Rust 逐包测试、打包和黑盒检查，release 工作流另在签名后的二进制上执行黑盒测试。联网下载在本地黑盒测试中替换为从已验证的产物目录读取，覆盖 `setup.sh --rust --dry-run` 的成功路径及重复校验项失败路径。

## 性能复测

在同一台机器上使用同一份面板资源。整改前按原审核的 Rust 编译命令构建，整改后使用打包流程构建。保留两份独立的已剥离符号、临时签名 Release 二进制。以下命令会覆盖本目录数据文件，复测时可先复制本目录和相邻的 `audit-20261212`。

```sh
caffeinate -i python3 -B docs/p0-20261212/compare.py "$BEFORE" "$AFTER"
caffeinate -i python3 -B docs/p0-20261212/recheck.py "$BEFORE" "$AFTER"
```

- `compare.py` 复用原审核的采样器、首帧测试和统计方法。旧脚本在终端按输入位置打印 net、rust，本目录落盘后统一为 before、after，两者均为 Rust。上次的 .NET 数据仅作为独立历史对照。
- `raw.json` 含二进制哈希、5 次启动时间、两轮采样与请求明细。`summary.json` 为汇总。每轮 CPU 和估算功率按累计计数差除以时间，内存按每秒快照均值，延迟合并两轮成功请求后使用最近秩分位数。
- 前两轮出现功率及轮询尾延迟上升，追加逆序验证。`reverse.json` 为先整改后、再整改前的一轮补测，核对二进制 SHA-256 后重复相同的负载。`combined.json` 合并所有三轮的资源及 HTTP 数据，报告使用此口径。启动和首帧仍采用首轮脚本的独立实验。
- `frames.json` 中 `info_ms` 为旧配置启动至接口可用，`cpu_ms` 从订阅起算，`total_ms` 从进程启动起算。`modes` 依次为配置与备份模式。`cli.json` 中数组依次为退出码、是否返回正确目录。
- 测试不调用正常用户的配置，未覆盖真实手机、网络往返、前台界面渲染、整机电池续航和长期内存走势。首条 CPU 数据延迟属原审查 P1，未在此轮调整。

构建时本机 `rust-objcopy` 找不到 `libLLVM.dylib`，出现符号剥离警告。两版均使用系统 `/usr/bin/strip` 处理产物再签名，未修改本机工具链。测试覆盖 12 个 Rust 包，另以已有录制样本复核了 14 项配置测试，未重复计数。应用包的 Clippy 严格检查通过，未将其结果外推到所有子包。

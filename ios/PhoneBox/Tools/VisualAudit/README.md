# 复测面板截图

这些工具只用于本机模拟器。正式应用的编译目录是 `PhoneBox/`，不会包含此目录。测试目标中只有旧版基准使用 WebKit。新版走工程内的原生面板，使用固定的真实响应和采样时刻。

## 采集

需要 Xcode、XcodeGen、本机运行的 Agent、旧版安装包内可信的 `PhoneBox.app/www` 和一台 2× iPad 模拟器。先核实当前启用的六页及顺序与 `report.py` 一致。布局不同要同步调整脚本的页名、数量和热图布局。使用新的私有工作目录，避免上轮截图影响结果。在 `ios/PhoneBox` 执行以下命令，把最后的路径换成旧版资源目录。

```sh
mkdir -p build
xcrun swiftc -O Tools/ComparePanels.swift -o build/compare-panels
mkdir -m 700 build/Parity && cd build/Parity
python3 -u ../../Tools/VisualAudit/capture.py /path/to/PhoneBox.app/www
```

服务只监听随机回环端口，使用随机路径。它读取本机 Agent 的配置、状态、工作会话、额度、进程、播放信息与封面。有天气坐标时使用已配置的位置向 Open-Meteo 读取预报。确认各请求返回成功，全程保留同一进程。请勿分享 `endpoint`、原图、布局数据、启动环境或工程副本。

在第二个终端进入同一 `build/Parity` 目录，执行 `bash ../../Tools/VisualAudit/build.sh`。脚本复制当前 Swift 源码到独立目标，注入只读接口、采样时间和初始状态。找不到待注入的代码会停止。产品的生命周期、交互、刷新动画和设备通信不在这项测试内。

1. 将 `out/Build/Products/Debug-iphonesimulator/PhoneBox.app` 安装至选定的模拟器，核对标识为 `net.oxog.phonebox.parity`。每次启动给这个测试应用传入环境变量 `ORIGIN`（本机 endpoint 文件的完整内容）和 `MODE`。
2. 依次以 `old`、`repeat`、`before` 模式单独启动。分别得到原版、原版重拍和改动前 SwiftUI。服务收到每组的最后一张 P5 后再启动下一次。L 表示横屏，P 表示竖屏，序号从 0 开始。
3. 修改原生代码后重新构建、安装并核对安装版本，依次以 `new` 和 `check` 模式启动两次。重拍前将相应前缀的 PNG 移出工作目录，防止中断后混用旧图。若只想检验两张截图，可直接执行 `../compare-panels 原版.png 新版.png`。
4. 执行 `python3 ../../Tools/VisualAudit/report.py`。它检查尺寸、完整性与两次重拍的稳定性，输出 CSV、Markdown 表格行和 `VISUAL_DIFF.svg`。只有原版和新版逐像素相同且两次重拍各自一致才返回 0。重拍不一致时另输出第二组跨版本对比 crosscheck.csv。任何非零退出均需检查。
5. 核对各页实际内容后只保留不含个人信息的统计和热图。停止采集进程，卸载独立测试应用并清除本次私有工作目录。

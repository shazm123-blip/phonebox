import SwiftUI
import PhoneBoxKit

struct RootView: View {
    @EnvironmentObject private var pairing: PairingStore
    @AppStorage(DinggaoAppearanceStorage.key) private var appearanceRaw = DinggaoAppearanceOverride.system.rawValue

    private var appearance: DinggaoAppearanceOverride {
        DinggaoAppearanceOverride(rawValue: appearanceRaw) ?? .system
    }

    var body: some View {
        Group {
            if let computer = pairing.computer {
                PanelScreen(computer: computer)
            } else {
                UnpairedView()
            }
        }
        .onAppear {
            DinggaoAppearanceStorage.applyToWindows(appearance)
        }
        .onChange(of: appearanceRaw) { _ in
            DinggaoAppearanceStorage.applyToWindows(appearance)
        }
        .sheet(item: $pairing.incomingPairLink) { link in
            PairConfirmationView(
                link: link,
                busy: pairing.isPairing,
                errorMessage: pairing.errorMessage,
                onCancel: { pairing.clearIncomingPairLink(link) },
                onConfirm: {
                    Task { @MainActor in
                        await pairing.pair(with: link)
                        if pairing.errorMessage == nil {
                            pairing.clearIncomingPairLink(link)
                        }
                    }
                }
            )
            .presentationDetentsCompat()
        }
    }
}

/// What the panel's client is built from; when any of it changes, the panel and its client are built again.
private struct PanelIdentity: Hashable {
    let shown: PairedComputer
    let pick: String?
    let paired: [PairedComputer]
}

/// The cable state of the current panel, for the options sheet, which outlives any one panel.
private final class USBStatus: ObservableObject {
    @Published var isConnected = false
}

/// The panel shares the screen with a toolbar for the paired computers: details, switching, pairing and Forget.
/// The toolbar and its sheets stay put while the panel under them is built again, so a switch of computers never
/// closes the options sheet or loses a pairing link being entered there.
private struct PanelScreen: View {
    let computer: PairedComputer
    @EnvironmentObject private var pairing: PairingStore
    @State private var showingOptions = false
    @StateObject private var usbStatus = USBStatus()

    var body: some View {
        // A new identity builds the panel again with a fresh client and USB link: switching computers (a page with
        // that computer's layout), pairing or forgetting one (the others to ask), pairing the same computer again
        // (new addresses or token), or a new pick (the computer to go back to, even when the pick is the computer
        // already on screen). An outstanding probe or pick check of the old client is discarded.
        PanelBody(
            computer: computer,
            others: pairing.others,
            preferred: pairing.pickElsewhere,
            status: usbStatus,
            onOpenOptions: { showingOptions = true }
        )
        .id(PanelIdentity(shown: computer, pick: pairing.preferredID, paired: pairing.computers))
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .sheet(isPresented: $showingOptions) {
            ComputerOptionsView(computer: computer, usb: usbStatus)
                .environmentObject(pairing)
        }
    }
}

/// The part built again with each identity: the native panel, its client and the USB link.
private struct PanelBody: View {
    let computer: PairedComputer
    let others: [PairedComputer]
    let preferred: PairedComputer?
    let status: USBStatus
    let onOpenOptions: () -> Void
    @EnvironmentObject private var pairing: PairingStore
    @StateObject private var usb: USBLink

    init(
        computer: PairedComputer,
        others: [PairedComputer],
        preferred: PairedComputer?,
        status: USBStatus,
        onOpenOptions: @escaping () -> Void
    ) {
        self.computer = computer
        self.others = others
        self.preferred = preferred
        self.status = status
        self.onOpenOptions = onOpenOptions
        _usb = StateObject(wrappedValue: USBLink(computer: computer))
    }

    var body: some View {
        PanelView(
            computer: computer,
            others: others,
            preferred: preferred,
            usb: usb,
            onSwitch: { from, found in pairing.follow(from: from, to: found.id) },
            onSelect: { id in pairing.choose(id, from: computer.id) },
            onOpenOptions: onOpenOptions
        )
        .onReceive(usb.$isConnected) { status.isConnected = $0 }
    }
}

private struct ComputerOptionsView: View {
    let computer: PairedComputer
    @ObservedObject var usb: USBStatus
    @EnvironmentObject private var pairing: PairingStore
    @Environment(\.dismiss) private var dismiss
    @AppStorage(DinggaoAppearanceStorage.key) private var appearanceRaw = DinggaoAppearanceOverride.system.rawValue
    @State private var confirmForgetCurrent = false
    @State private var pendingForgetSwipe: PairedComputer?

    private var appearance: DinggaoAppearanceOverride {
        DinggaoAppearanceOverride(rawValue: appearanceRaw) ?? .system
    }

    var body: some View {
        CompatNavigation {
            Form {
                if pairing.errorMessage != nil || pairing.linkErrorMessage != nil {
                    Section {
                        if let message = pairing.errorMessage {
                            Label(message, systemImage: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                        }
                        if let message = pairing.linkErrorMessage {
                            Label(message, systemImage: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                        }
                    }
                }
                Section {
                    Picker("外观", selection: $appearanceRaw) {
                        ForEach(DinggaoAppearanceOverride.allCases, id: \.rawValue) { mode in
                            Text(mode.localizedTitle).tag(mode.rawValue)
                        }
                    }
                    .pickerStyle(.segmented)
                    .accessibilityLabel("外观模式")
                } header: {
                    Text("外观")
                } footer: {
                    Text("仅影响本机显示；选择浅色或深色时会优先于电脑端主题。")
                }
                Section {
                    ForEach(pairing.computers) { item in
                        Button {
                            pairing.choose(item.id)
                            dismiss()
                        } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(item.name)
                                        .foregroundStyle(Color.primary)
                                    Text(item.hosts.joined(separator: ", "))
                                        .font(.caption.monospacedDigit())
                                        .foregroundStyle(Color.secondary)
                                    if item.id == pairing.preferredID, item.id != computer.id {
                                        Text("首选电脑：恢复响应后将自动切回")
                                            .font(.caption)
                                            .foregroundStyle(Color.orange)
                                    }
                                }
                                Spacer()
                                if item.id == computer.id {
                                    Image(systemName: "checkmark")
                                        .foregroundStyle(.tint)
                                        .accessibilityLabel("当前选中")
                                }
                            }
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                    }
                    .onDelete { offsets in
                        if let first = offsets.first, pairing.computers.indices.contains(first) {
                            pendingForgetSwipe = pairing.computers[first]
                        }
                    }
                    NavigationLink {
                        UnpairedView(addingAnother: true) {
                            dismiss()
                        }
                        .environmentObject(pairing)
                    } label: {
                        Label("配对另一台电脑", systemImage: "plus.circle")
                            .frame(minHeight: 44)
                    }
                } header: {
                    Text("已配对列表")
                } footer: {
                    Text("点按可切换显示的电脑。若 30 秒无响应将自动切换到其他在线电脑，恢复后自动切回。双系统电脑只需分别配对一次即可自动跟随。")
                }
                Section("当前电脑") {
                    InfoRow("名称", value: computer.name)
                    InfoRow("地址", value: computer.hosts.joined(separator: ", "))
                    InfoRow("端口", value: String(computer.port))
                }
                Section("安全证书") {
                    Text(computer.fingerprint)
                        .font(.system(.caption, design: .monospaced))
                        .textSelection(.enabled)
                    InfoRow("核对码", value: computer.checkCode)
                        .font(.system(.body, design: .monospaced))
                }
                Section {
                    InfoRow("USB 数据线", value: usb.isConnected ? "已连接" : "未连接")
                } footer: {
                    Text("保持电脑端运行即可自动建立 USB 连接；USB 复用已有证书与令牌，无需依赖 Wi-Fi。")
                }
                Section {
                    Button("忘记此电脑", role: .destructive) {
                        confirmForgetCurrent = true
                    }
                    .frame(minHeight: 44)
                } footer: {
                    Text("配对凭证保存在 iOS 钥匙串中，忘记后将清除该电脑的访问令牌。")
                }
            }
            .navigationTitle("已配对电脑")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成") { dismiss() }
                }
            }
            .confirmationDialog(
                "忘记「\(computer.name)」？",
                isPresented: $confirmForgetCurrent,
                titleVisibility: .visible
            ) {
                Button("忘记此电脑", role: .destructive) {
                    pairing.forget(computer.id)
                    if pairing.errorMessage == nil { dismiss() }
                }
                Button("取消", role: .cancel) {}
            } message: {
                Text("将从钥匙串删除此电脑的访问令牌，后续需要重新扫码配对。")
            }
            .confirmationDialog(
                "忘记「\(pendingForgetSwipe?.name ?? "")」？",
                isPresented: Binding(
                    get: { pendingForgetSwipe != nil },
                    set: { if !$0 { pendingForgetSwipe = nil } }
                ),
                titleVisibility: .visible,
                presenting: pendingForgetSwipe
            ) { target in
                Button("忘记此电脑", role: .destructive) {
                    pairing.forget(target.id)
                    pendingForgetSwipe = nil
                    if pairing.computer == nil && pairing.errorMessage == nil { dismiss() }
                }
                Button("取消", role: .cancel) { pendingForgetSwipe = nil }
            } message: { _ in
                Text("将从钥匙串删除此电脑的访问令牌。")
            }
        }
        .onAppear {
            DinggaoAppearanceStorage.applyToWindows(appearance)
        }
        .onChange(of: appearanceRaw) { _ in
            DinggaoAppearanceStorage.applyToWindows(appearance)
        }
        .compatMediumLargeDetents()
    }
}

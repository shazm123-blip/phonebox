import SwiftUI

@main
struct PhoneBoxApp: App {
    @StateObject private var pairing = PairingStore()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(pairing)
                .tint(DinggaoStage.adaptiveAccent)
                .onOpenURL { url in
                    pairing.open(url)
                }
        }
    }
}

import UIKit

/// Battery level and power source for the native panel and the agent charge guard.
final class PhoneBattery {
    private var observers: [NSObjectProtocol] = []

    /// `level` is -1 when iOS does not know it (the Simulator).
    static func snapshot() -> [String: Any] {
        let level = UIDevice.current.batteryLevel
        let state = UIDevice.current.batteryState
        return [
            "level": level < 0 ? -1 : Int((level * 100).rounded()),
            "plugged": state == .charging || state == .full,
        ]
    }

    /// Turns battery monitoring on (iOS reports no level without it) and calls `onChange` whenever the level or the
    /// charging state changes, and when the app comes back to the front.
    func start(onChange: @escaping () -> Void) {
        UIDevice.current.isBatteryMonitoringEnabled = true
        guard observers.isEmpty else { return }
        let names = [
            UIDevice.batteryLevelDidChangeNotification,
            UIDevice.batteryStateDidChangeNotification,
            UIApplication.willEnterForegroundNotification,
        ]
        observers = names.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in onChange() }
        }
    }

    /// Monitoring stays on: when the panel is built again, the new one may start before this one stops.
    func stop() {
        observers.forEach { NotificationCenter.default.removeObserver($0) }
        observers.removeAll()
    }
}

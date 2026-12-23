import Foundation
import XCTest
@testable import PhoneBoxKit

final class ThermalTelemetryMathTests: XCTestCase {
    private func sampleJSON() -> String {
        """
        {
          "updatedAt": 1797549600,
          "host": { "model": "Mac17,12", "chip": "Apple M5 Pro", "readOnly": true },
          "fanMode": "auto",
          "fans": [
            { "id": "fan0", "name": "Left fan", "rpm": 2861, "minRpm": 1350, "maxRpm": 5349, "targetRpm": 2876, "mode": "auto", "pct": 37.8 },
            { "id": "fan1", "name": "Right fan", "rpm": 3073, "minRpm": 1458, "maxRpm": 5777, "targetRpm": 3106, "mode": "auto", "pct": 37.4 }
          ],
          "temps": {
            "cpu": 51.2,
            "gpu": 49.0,
            "ssd": 28.4,
            "battery": 30.1,
            "peak": 54.0,
            "status": "normal",
            "dominantSensor": "cpu",
            "dominantTemp": 51.2
          },
          "cpu": {
            "pct": 21.0,
            "freqGhz": 3.97,
            "maxFreqGhz": 4.61,
            "pCoreCount": 6,
            "eCoreCount": 12,
            "cores": [
              { "index": 0, "kind": "e", "load": 14.0 },
              { "index": 1, "kind": "e", "load": 28.0 },
              { "index": 2, "kind": "p", "load": 68.0 },
              { "index": 3, "kind": "p", "load": 62.0 }
            ]
          },
          "memory": {
            "usedGb": 34.8,
            "totalGb": 128.0,
            "activeGb": 21.2,
            "wiredGb": 7.6,
            "compressedGb": 6.0,
            "cachedGb": 12.0,
            "freeGb": 81.2,
            "pressurePct": 27.2
          },
          "network": {
            "downBps": 2100000,
            "upBps": 27400,
            "historyDown": [0, 12000, 2100000],
            "historyUp": [0, 4000, 27400]
          },
          "gpu": {
            "name": "Apple M5 Pro",
            "pct": 51.0,
            "temp": 49.0,
            "history": [18.0, 24.0, 51.0]
          },
          "storage": {
            "name": "Macintosh HD",
            "usedGb": 1380.0,
            "totalGb": 4000.0,
            "readBps": 4500000,
            "writeBps": 1200000,
            "historyRead": [0, 4500000],
            "historyWrite": [10000, 1200000]
          },
          "power": {
            "hasBattery": true,
            "batteryPct": 80.0,
            "externalConnected": true,
            "isCharging": false,
            "fullyCharged": false,
            "adapterWatts": 42.0,
            "systemWatts": 42.0,
            "batteryWatts": 0.0,
            "adapterRatedWatts": 140.0
          },
          "topApps": {
            "appCount": 13,
            "totalCpuPct": 21.0,
            "apps": [
              { "name": "WindowServer", "title": "WindowServer", "cpu": 4.2, "memMb": 320.0, "count": 1 },
              { "name": "OrbStack", "title": "OrbStack", "cpu": 3.1, "memMb": 1480.0, "count": 4 },
              { "name": "PhoneBoxAgent", "title": "PhoneBox", "cpu": 2.8, "memMb": 18.0, "count": 1 }
            ]
          },
          "uptimeSec": 509506,
          "series": {
            "10m": [
              { "t": 1797549000, "cpu": 44.0, "gpu": 42.0, "ssd": 28.0, "battery": 30.0, "fanRpm": 2400, "fanPct": 30.0 },
              { "t": 1797549600, "cpu": 51.2, "gpu": 49.0, "ssd": 28.4, "battery": 30.1, "fanRpm": 2967, "fanPct": 37.6 }
            ],
            "30m": [],
            "1h": []
          }
        }
        """
    }

    func testParsesFullThermalSnapshotAndCalculatesFanFractions() {
        let value = PanelValue.parse(Data(sampleJSON().utf8))
        guard let snap = ThermalTelemetryMath.parse(value) else {
            return XCTFail("Expected ThermalSnapshot")
        }
        XCTAssertEqual(snap.host.chip, "Apple M5 Pro")
        XCTAssertTrue(snap.host.readOnly)
        XCTAssertEqual(snap.activeModeSegment, .auto)
        XCTAssertEqual(snap.fans.count, 2)
        XCTAssertEqual(snap.fans[0].name, "Left fan")
        XCTAssertEqual(snap.fans[0].actualFraction, (2861.0 - 1350.0) / (5349.0 - 1350.0), accuracy: 0.001)
        XCTAssertEqual(snap.fans[1].targetFraction, (3106.0 - 1458.0) / (5777.0 - 1458.0), accuracy: 0.001)
        XCTAssertEqual(snap.temps.status, .normal)
        XCTAssertEqual(snap.cpu.cores.count, 4)
        XCTAssertFalse(snap.cpu.cores[0].isPerformance)
        XCTAssertTrue(snap.cpu.cores[2].isPerformance)
        XCTAssertEqual(snap.series(for: .m10).count, 2)
        XCTAssertEqual(snap.peakTemp(for: .m10), 54.0)
    }

    func testMemoryMatrixConservesExactCellCount() {
        let mem = ThermalMemoryInfo(
            usedGb: 34.8,
            totalGb: 128.0,
            activeGb: 21.2,
            wiredGb: 7.6,
            compressedGb: 6.0,
            cachedGb: 12.0,
            freeGb: 81.2,
            pressurePct: 27.2
        )
        let cells = mem.matrixCells(count: 32)
        XCTAssertEqual(cells.count, 32)
        XCTAssertEqual(cells.filter { $0 == .active }.count, 7)
        XCTAssertEqual(cells.filter { $0 == .compressed }.count, 2)
        XCTAssertEqual(cells.filter { $0 == .cached }.count, 3)
        XCTAssertEqual(cells.filter { $0 == .free }.count, 20)
    }

    func testTemperatureBoundsProduceClean10DegreeTicks() {
        let pts = [
            ThermalSeriesPoint(timestamp: 100, cpu: 43, gpu: 41, ssd: 28, battery: 30, fanRpm: 0, fanPct: 0),
            ThermalSeriesPoint(timestamp: 200, cpu: 52, gpu: 49, ssd: 29, battery: 30, fanRpm: 2800, fanPct: 40),
        ]
        let bounds = ThermalTelemetryMath.temperatureBounds(for: pts)
        XCTAssertEqual(bounds.minC, 20)
        XCTAssertEqual(bounds.maxC, 60)
        XCTAssertEqual(bounds.ticks, [20, 30, 40, 50, 60])

        let widePts = [
            ThermalSeriesPoint(timestamp: 100, cpu: 78, gpu: 71, ssd: 35, battery: 34, fanRpm: 2000, fanPct: 32),
        ]
        let wideBounds = ThermalTelemetryMath.temperatureBounds(for: widePts)
        XCTAssertEqual(wideBounds.ticks, [30, 50, 70, 90])
    }

    func testFormattingHelpersMatchFanitoConventions() {
        XCTAssertEqual(ThermalTelemetryMath.formatCompactMemory(usedGb: 34.8, totalGb: 128.0), "34.8 GB / 128 GB")
        XCTAssertEqual(ThermalTelemetryMath.formatStoragePair(usedGb: 1380.0, totalGb: 4000.0), "1.38 TB / 4 TB")
        XCTAssertEqual(ThermalTelemetryMath.formatStoragePair(usedGb: 312.0, totalGb: 512.0), "312 GB / 512 GB")
        XCTAssertEqual(ThermalTelemetryMath.formatCompactBytesRate(2_100_000), "2.1 MB")
        XCTAssertEqual(ThermalTelemetryMath.formatCompactBytesRate(2_100_000, ultraCompact: true), "2.1M")
        XCTAssertEqual(ThermalTelemetryMath.formatCompactBytesRate(27_400), "27 KB")
        XCTAssertEqual(ThermalTelemetryMath.formatCompactBytesRate(649_000, ultraCompact: true), "649K")
        XCTAssertEqual(ThermalTelemetryMath.formatWatts(42.0), "42 W")
        XCTAssertEqual(ThermalTelemetryMath.formatGhz(3.97), "3.97 GHz")

        let up = ThermalTelemetryMath.uptimeParts(5 * 86_400 + 21 * 3_600 + 31 * 60 + 46)
        XCTAssertEqual(up, ThermalUptimeParts(days: 5, hours: 21, minutes: 31, seconds: 46))
    }

    func testLogSeriesAndDiskWavePadding() {
        let dots = ThermalTelemetryMath.normalizedLogSeries([0, 1024, 1_000_000], count: 8)
        XCTAssertEqual(dots.count, 8)
        XCTAssertEqual(dots[0], 0.0)
        XCTAssertEqual(dots[7], 1.0, accuracy: 0.001)

        let waves = ThermalTelemetryMath.normalizedDiskWaves(reads: [500_000], writes: [0], count: 6)
        XCTAssertEqual(waves.count, 6)
        XCTAssertEqual(waves[0].read, 0.0)
        XCTAssertEqual(waves[5].read, 1.0, accuracy: 0.001)
        XCTAssertEqual(waves[5].write, 0.0)
    }
}

// Build with swiftc -O Tools/ComparePanels.swift -o build/compare-panels
// Usage: compare-panels [--tiles directory] reference.png candidate.png [more pairs ...]
import CoreGraphics
import Foundation
import ImageIO

struct Raster {
    let width: Int
    let height: Int
    let pixels: [UInt8]

    init(_ path: String) throws {
        let url = URL(fileURLWithPath: path)
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
            let image = CGImageSourceCreateImageAtIndex(src, 0, nil),
            let space = CGColorSpace(name: CGColorSpace.sRGB)
        else { throw Failure.unreadable(path) }
        let w = image.width
        let h = image.height
        var data = [UInt8](repeating: 0, count: w * h * 4)
        try data.withUnsafeMutableBytes { buf in
            guard
                let ctx = CGContext(
                    data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: space,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)
            else { throw Failure.unreadable(path) }
            ctx.setBlendMode(.copy)
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        }
        width = w
        height = h
        pixels = data
    }
}
enum Failure: Error {
    case unreadable(String)
    case dimensions(String)
    case usage
}
func compare() throws -> Bool {
    var args = Array(CommandLine.arguments.dropFirst())
    var output: URL?
    if args.first == "--tiles" {
        guard args.count >= 4 else { throw Failure.usage }
        output = URL(fileURLWithPath: args[1], isDirectory: true)
        args.removeFirst(2)
    }
    guard !args.isEmpty, args.count % 2 == 0 else { throw Failure.usage }
    var exact = true
    print("image,width,height,pixels,changedRGBA,maxChannelDeltaGT8,meanAbsRGB")
    for i in stride(from: 0, to: args.count, by: 2) {
        let ref = try Raster(args[i])
        let result = try Raster(args[i + 1])
        guard ref.width == result.width, ref.height == result.height else { throw Failure.dimensions(args[i + 1]) }
        let columns = (ref.width + 63) / 64
        var tiles = [Int](repeating: 0, count: output == nil ? 0 : columns * ((ref.height + 63) / 64))
        var changed = 0
        var large = 0
        var total = 0
        for p in stride(from: 0, to: ref.pixels.count, by: 4) {
            var peak = 0
            for c in 0..<4 {
                let diff = abs(Int(ref.pixels[p + c]) - Int(result.pixels[p + c]))
                peak = max(peak, diff)
                if c < 3 { total += diff }
            }
            if peak > 0 { changed += 1 }
            if peak > 8 {
                large += 1
                if output != nil {
                    let pixel = p / 4
                    tiles[(pixel / ref.width / 64) * columns + pixel % ref.width / 64] += 1
                }
            }
        }
        if let output {
            let name = URL(fileURLWithPath: args[i + 1]).lastPathComponent
            try JSONEncoder().encode(tiles).write(
                to: output.appendingPathComponent(name + ".tiles.json"), options: .atomic)
        }
        let count = ref.width * ref.height
        let mae = String(format: "%.5f", Double(total) / Double(count * 3))
        print(
            "\(URL(fileURLWithPath:args[i+1]).lastPathComponent),\(ref.width),\(ref.height),\(count),\(changed),\(large),\(mae)"
        )
        exact = exact && changed == 0
    }
    return exact
}
do { exit(try compare() ? 0 : 1) } catch {
    FileHandle.standardError.write(
        Data("compare-panels [--tiles directory] reference.png candidate.png [more pairs ...] — \(error)\n".utf8))
    exit(2)
}

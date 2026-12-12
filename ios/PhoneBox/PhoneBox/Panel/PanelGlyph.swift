import SwiftUI

/// Coordinates are in the original panel's 24-point icon grid. The control
/// supplies the tap target and accessibility label independently of the glyph.
enum PanelGlyph: Shape {
    case pages, pause, play, previous, next, speaker, muted
    func path(in rect: CGRect) -> Path {
        var p = Path()
        func box(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) {
            p.addRect(CGRect(x: x, y: y, width: w, height: h))
        }
        func polygon(_ points: [(CGFloat, CGFloat)]) {
            p.addLines(points.map { CGPoint(x: $0.0, y: $0.1) })
            p.closeSubpath()
        }
        switch self {
        case .pages:
            for x: CGFloat in [4, 13] { for y: CGFloat in [4, 13] { box(x, y, 7, 7) } }
        case .pause:
            box(7, 5, 4, 14)
            box(13, 5, 4, 14)
        case .play: polygon([(8, 5), (8, 19), (19, 12)])
        case .previous:
            box(6, 5, 2, 14)
            polygon([(20, 5), (20, 19), (9.5, 12)])
        case .next:
            box(16, 5, 2, 14)
            polygon([(4, 5), (4, 19), (14.5, 12)])
        case .speaker, .muted:
            polygon([(4, 9), (4, 15), (8, 15), (13, 19), (13, 5), (8, 9)])
            if self == .speaker {
                p.move(to: CGPoint(x: 13, y: 8))
                p.addCurve(
                    to: CGPoint(x: 13, y: 16), control1: CGPoint(x: 16.33, y: 9.67),
                    control2: CGPoint(x: 16.33, y: 14.33))
                p.closeSubpath()
            } else {
                polygon([
                    (16.6, 12), (18.8, 9.8), (17.4, 8.4), (15.2, 10.6), (13, 8.4), (11.6, 9.8), (13.8, 12),
                    (11.6, 14.2), (13, 15.6), (15.2, 13.4), (17.4, 15.6), (18.8, 14.2),
                ])
            }
        }
        return p.applying(
            CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: rect.width / 24, y: rect.height / 24))
    }
}
struct PanelDrop: Shape {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: 19, y: 15))
        p.addCurve(to: CGPoint(x: 16, y: 9.5), control1: CGPoint(x: 19, y: 13), control2: CGPoint(x: 18, y: 11.1))
        p.addCurve(to: CGPoint(x: 12, y: 3), control1: CGPoint(x: 14, y: 7.9), control2: CGPoint(x: 12.5, y: 5.5))
        p.addCurve(to: CGPoint(x: 8, y: 9.5), control1: CGPoint(x: 11.5, y: 5.5), control2: CGPoint(x: 10, y: 7.9))
        p.addCurve(to: CGPoint(x: 5, y: 15), control1: CGPoint(x: 6, y: 11.1), control2: CGPoint(x: 5, y: 13))
        p.addArc(center: CGPoint(x: 12, y: 15), radius: 7, startAngle: .degrees(180), endAngle: .zero, clockwise: true)
        p.closeSubpath()
        return p.applying(CGAffineTransform(scaleX: rect.width / 24, y: rect.height / 24))
    }
}

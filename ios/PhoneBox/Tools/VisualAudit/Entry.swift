// Standalone simulator comparison target. Never included in the shipping target.
import PhoneBoxKit
import SwiftUI
import WebKit

let origin = ProcessInfo.processInfo.environment["ORIGIN"]!
@main struct AuditApp: App {
    var body: some Scene { WindowGroup { Stage().ignoresSafeArea() } }
}
struct Stage: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> AuditVC { AuditVC() }
    func updateUIViewController(_ c: AuditVC, context: Context) {}
}
@MainActor final class AuditVC: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        Task { do { try await run() } catch { print(error) } }
    }
    func delay(_ ms: Int) async { try? await Task.sleep(nanoseconds: UInt64(ms) * 1_000_000) }
    func upload(_ name: String, _ data: Data) async throws {
        var r = URLRequest(url: URL(string: origin + name)!)
        r.httpMethod = "POST"
        r.httpBody = data
        let (_, response) = try await URLSession.shared.data(for: r)
        precondition((response as? HTTPURLResponse)?.statusCode == 200)
    }
    func get(_ k: String) async throws -> Value {
        let (d, _) = try await URLSession.shared.data(from: URL(string: origin + "agent/api/" + k)!)
        return Value.parse(d)
    }
    func run() async throws {
        let mode = ProcessInfo.processInfo.environment["MODE"]!
        let config = try await get("config")
        let state = try await get("state")
        let pc = PairedComputer(name: state["host"].string, hosts: [], port: 8765, token: "", fingerprint: "")
        let model = PanelModel(
            computer: pc, others: [], preferred: nil, usb: USBLink(computer: pc), onSwitch: { _, _ in },
            onSelect: { _ in })
        model.configure(config)
        model.state(state)
        for key in ["weather", "work", "quotas", "procs?top=200"] { model.feed(key).set(try await get(key)) }
        for dim in ["L", "P"] {
            let size = dim == "L" ? CGSize(width: 1024, height: 724) : CGSize(width: 768, height: 980)
            let rect = CGRect(origin: .zero, size: size)
            if mode == "old" || mode == "repeat" {
                let config = WKWebViewConfiguration()
                config.websiteDataStore = .nonPersistent()
                let js = """
                    const captureTime=\(state["ts"].int());
                    const RealDate=Date;
                    window.Date=class extends RealDate {constructor(...args){super(...(args.length?args:[captureTime]))}static now(){return captureTime}};
                    const startedAt=performance.now();
                    performance.now=()=>startedAt;
                    const originalFetch=window.fetch;
                    window.fetch=function(u,o){
                        if(typeof u==="string"&&u.startsWith("https://api.open-meteo.com"))u="/agent/api/weather";
                        if(typeof u==="string"&&u.startsWith("/agent/"))u="\(origin)"+u.slice(1);
                        return originalFetch.call(this,u,o)
                    };
                    let setter=Object.getOwnPropertyDescriptor(HTMLImageElement.prototype,'src');
                    Object.defineProperty(HTMLImageElement.prototype,'src',{...setter,set(u){return setter.set.call(this,typeof u=='string'&&u.startsWith('/agent/')?'\(origin)'+u.slice(1):u)}});
                    """
                config.userContentController.addUserScript(
                    WKUserScript(source: js, injectionTime: .atDocumentStart, forMainFrameOnly: true))
                let web = WKWebView(frame: rect, configuration: config)
                web.scrollView.contentInsetAdjustmentBehavior = .never
                view.addSubview(web)
                web.load(URLRequest(url: URL(string: origin + "index.html")!))
                await delay(3300)
                for i in model.pages.indices {
                    let suffix = dim + String(i)
                    _ = try await web.evaluateJavaScript("void import('./main.js').then(m=>m.goPage(\(i),true))")
                    await delay(1500)
                    let metrics = try await web.evaluateJavaScript(
                        """
                        JSON.stringify({width:innerWidth,height:innerHeight,lang:document.documentElement.lang,ambient:getComputedStyle(document.body).getPropertyValue('--ambient'),shift:[getComputedStyle(document.body).getPropertyValue('--shift-x'),getComputedStyle(document.body).getPropertyValue('--shift-y')],nodes:[...document.querySelectorAll('#dots,#dots *, .grid,.w,.w *')].map(n=>{let r=n.getBoundingClientRect(),s=getComputedStyle(n);return [n.className?.baseVal||String(n.className),r.x,r.y,r.width,r.height,s.fontSize,s.fontWeight,s.backgroundColor,s.color,s.borderRadius,s.lineHeight,s.letterSpacing]}).filter(n=>n[1]<innerWidth&&n[1]+n[3]>0&&n[3]>0)})
                        """)
                    if let m = metrics as? String {
                        try await upload((mode == "old" ? "rect" : "check") + suffix + ".json", Data(m.utf8))
                    }
                    let shot = try await web.takeSnapshot(configuration: nil)
                    try await upload(mode + suffix + ".png", shot.pngData()!)
                }
                web.removeFromSuperview()
            } else {
                let vc = UIHostingController(rootView: PanelView(measured: model).preferredColorScheme(.dark))
                vc.view.frame = rect
                if #available(iOS 16.4, *) { vc.safeAreaRegions = [] }
                addChild(vc)
                view.addSubview(vc.view)
                vc.didMove(toParent: self)
                for i in model.pages.indices {
                    model.select(model.pages[i].id)
                    await delay(i == 0 ? 3300 : 900)
                    let fmt = UIGraphicsImageRendererFormat()
                    fmt.scale = 2
                    fmt.opaque = true
                    let renderer = UIGraphicsImageRenderer(size: size, format: fmt)
                    func render() -> UIImage {
                        renderer.image { _ in
                            precondition(vc.view.drawHierarchy(in: rect, afterScreenUpdates: true))
                        }
                    }
                    // Allow image decoding and compositing to settle before sampling.
                    _ = render()
                    await delay(200)
                    let shot = render()
                    try await upload(mode + dim + String(i) + ".png", shot.pngData()!)
                }
                vc.view.removeFromSuperview()
                vc.removeFromParent()
            }
        }
    }
}

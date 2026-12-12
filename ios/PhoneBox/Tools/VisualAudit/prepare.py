"""Create an isolated simulator target. Only data source, lifecycle and sample time are injected."""
from pathlib import Path
import json
import shutil
import urllib.request

if not Path("endpoint").exists() or Path.cwd().name != "Parity":
    raise SystemExit("Start capture.py in build/Parity first")
shutil.copytree("../../PhoneBox", "Audit", dirs_exist_ok=True)
s = Path("../../project.yml").read_text().replace("path: PhoneBoxKit", "path: ../../PhoneBoxKit")
s = s.replace("- path: PhoneBox", "- path: Audit").replace("net.oxog.phonebox.ios", "net.oxog.phonebox.parity")
Path("project.yml").write_text(s.replace("        UILaunchScreen:", "        NSAppTransportSecurity:\n          NSAllowsLocalNetworking: true\n        UILaunchScreen:"))
stamp = json.load(urllib.request.urlopen(Path("endpoint").read_text()+"agent/api/state"))["ts"]
date = "Date(timeIntervalSince1970: " + str(stamp/1000) + ")"


def patch(path, *changes):
    f = Path("Audit/Panel/"+path+".swift")
    s = f.read_text()
    for old, new in changes:
        if old not in s:
            raise ValueError("Audit patch no longer applicable to "+path+" "+old)
        s = s.replace(old,new)
    f.write_text(s)


patch("PanelView", ("    private var background:", "    init(measured:PanelModel) { _model = StateObject(wrappedValue:measured) }\n    private var background:"),
      ("model.start()", "model.touch()"), ("Int(date.timeIntervalSince1970","Int("+date+".timeIntervalSince1970"))
patch("PanelModel", ("private func state(", "func state("))
patch("ClockCards", ("context.date",date))
patch("SystemCards", ("Date()",date))
patch("WorkCards", ("Date()",date))
patch("MediaCards", ("position(clock.date)", "position(feed.receivedAt)"))
client = Path("Audit/Networking/AgentClient.swift")
s = client.read_text()
s = s[:s.index("        // A request this client")] + '''        guard method == "GET", let url=URL(string:origin+"agent"+pathAndQuery), let (body,r) = try? await URLSession.shared.data(from:url),let http=r as? HTTPURLResponse else {return nil}
        return AgentReply(status:http.statusCode,contentType:http.mimeType,body:body)
    }
''' + s[s.index("    /// "+chr(96)+"method"+chr(96)+" is GET"):]
client.write_text(s)
shutil.copyfile("../../Tools/VisualAudit/Entry.swift","Audit/PhoneBoxApp.swift")

"""Compare installer behavior using only throwaway configuration files."""
from pathlib import Path
import json, tempfile, subprocess, sys
for name,executable in zip(('net','rust'),sys.argv[1:]):
    with tempfile.TemporaryDirectory() as d:
        home=Path(d)
        config=home/'config.json'
        config.write_text('{"port":17890}')
        def call(*args):
            p=subprocess.run([str(Path(executable).resolve()),'--config',str(config),'--print-install-dir',*args],
                             cwd=d,env=dict(HOME=d,TMPDIR=d,PATH='/usr/bin:/bin'),capture_output=True,timeout=8)
            return p.returncode,p.stdout.decode().strip().endswith('/PhoneBox/app')
        usb=home/'ignored'
        port=home/'report'
        out={'read':call('--write-port',str(port),'--write-ignored-usb',str(usb)),
             'port_file':port.is_file(),'usb_file':usb.is_file(),'save':call('--save-port','17891'),
             'saved':json.loads(config.read_text()).get('port'),'invalid':call('--save-port','abc')}
        print(name,json.dumps(out))

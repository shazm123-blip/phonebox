"""Test time to usable CPU telemetry with the Agent's SSE stream, plus config mode migration."""
from measure import *
def check(binary,wait):
    with tempfile.TemporaryDirectory() as d:
        with socket.socket() as s:
            s.bind(('127.0.0.1',0))
            port=s.getsockname()[1]
        cfg=Path(d)/'config.json'
        bak=Path(d)/'config.json.bak'
        for f in (cfg,bak):
            f.write_text(json.dumps({'lan':{'enabled':False,'token':'dummy','webhookToken':'dummy2'},
                    'updates':{'auto':False},'deviceSerial':'__audit_no_device__'}))
            f.chmod(0o644)
        t=now()
        p=subprocess.Popen([binary,'--config',str(cfg),'--port',str(port)],
            env=dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin',HOME=d,TMPDIR=d,LANG='en_US.UTF-8',
                     PHONEBOX_NO_MENU_BAR='1',ANDROID_ADB_SERVER_PORT='1'),
            cwd=d,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,start_new_session=True)
        c=http.client.HTTPConnection('127.0.0.1',port,timeout=6)
        try:
            while fetch(port,'info')[1]!=200:
                if now()-t>20 or p.poll()!=None: raise RuntimeError('startup failed')
                time.sleep(.002)
            info=now()
            time.sleep(wait)
            t1=now()
            c.request('GET','/api/stream',headers={'Accept':'text/event-stream'})
            res=c.getresponse()
            assert res.status==200
            first=None
            while now()-t1<8:
                line=res.readline()
                if not line: break
                if line.startswith(b'data:'):
                    obj=json.loads(line[5:])
                    if 'pc' not in obj: continue
                    if first is None: first=now()
                    if (obj['pc'] or {}).get('cpu') is not None:
                        ready=now()
                        return dict(info_ms=round((info-t)*1e3,3),wait_s=wait,
                            first_state_ms=round((first-t1)*1e3,3),cpu_ms=round((ready-t1)*1e3,3),
                            total_ms=round((ready-t)*1e3,3),pc_keys=sorted(obj['pc']),
                            modes=[oct(f.stat().st_mode & 0o777) for f in (cfg,bak)])
            raise RuntimeError('no valid cpu')
        finally:
            c.close()
            p.terminate()
            try: p.wait(6)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
                raise

if __name__=='__main__':
    files=dict(zip(('net','rust'),[Path(p).resolve() for p in sys.argv[1:3]]))
    results={k:[] for k in files}
    for i,wait in enumerate([0,0,0,5,5,5]):
        for k in list(files)[::(-1)**i]:
            results[k].append(check(files[k],wait))
            print(k,wait,results[k][-1]['cpu_ms'],flush=True)
            Path(sys.argv[3]).write_text(json.dumps(results,indent=1)+'\n')

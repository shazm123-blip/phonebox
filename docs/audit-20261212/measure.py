"""Run on macOS with Python 3.10+. Usage: python3 measure.py DOTNET_BIN RUST_BIN output.json"""
import contextlib, ctypes as C, hashlib, http.client, json, os, socket
import subprocess, sys, tempfile, threading, time
from time import perf_counter as now
from pathlib import Path

POLL = ['state','procs?top=10','work','quotas','info']
BURST = ['settings','catalog','push']
FIELDS = ['elapsed_s','cpu_s','rss_MiB','footprint_MiB','pkg_idle','interrupt','energy_mJ','million_insns']

def fetch(port, path, shapes=None):
    conn = http.client.HTTPConnection('127.0.0.1',port,timeout=3)
    start = now()
    try:
        conn.request('GET','/api/'+path,headers={'Connection':'close'})
        res = conn.getresponse()
        body = res.read()
        ms = round((now()-start)*1000,4)
        if shapes is not None and path not in shapes:
            try:
                obj = json.loads(body)
                shapes[path] = sorted(obj) if isinstance(obj,dict) else type(obj).__name__
                if path=='state' and isinstance(obj.get('pc'),dict):
                    shapes['state.pc'] = sorted(obj['pc'])
            except Exception:
                shapes[path] = 'unparsed'
        return [path,res.status,len(body),ms]
    except Exception as e:
        return [path,type(e).__name__,0,None]
    finally:
        conn.close()

@contextlib.contextmanager
def serve(binary):
    with tempfile.TemporaryDirectory() as d:
        with socket.socket() as s:
            s.bind(('127.0.0.1',0))
            port = s.getsockname()[1]
        env = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin',HOME=d,TMPDIR=d,
                   PHONEBOX_NO_MENU_BAR='1',LANG='en_US.UTF-8',ANDROID_ADB_SERVER_PORT='1')
        t = now()
        p = subprocess.Popen([binary,'--config',d+'/config.json','--port',str(port)],
                cwd=d,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,start_new_session=True)
        try:
            while fetch(port,'info')[1]!=200:
                if now()-t>20 or p.poll()!=None: raise RuntimeError('startup failed')
                time.sleep(.002)
            yield port,p.pid,round((now()-t)*1000,3)
        finally:
            if p.poll() is None: p.terminate()
            try: p.wait(6)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
                raise
            if p.returncode: raise RuntimeError(f'exit {p.returncode}')

def stream(port,t,length,frames):
    c = http.client.HTTPConnection('127.0.0.1',port,timeout=5)
    try:
        c.request('GET','/api/stream',headers={'Accept':'text/event-stream'})
        r=c.getresponse()
        if r.status!=200: raise RuntimeError(str(r.status))
        typ='message'
        while now()<t+length:
            line=r.readline()
            if not line: raise EOFError()
            if now()>=t+length: break
            if line.startswith(b'event:'): typ=line[6:].strip().decode()
            if line.startswith(b'data:'): frames.append([round(now()-t,4),typ,len(line)])
            if not line.strip(): typ='message'
    except Exception as e: frames.append([round(now()-t,4),'error:'+type(e).__name__,0])
    finally: c.close()

def until(t):
    time.sleep(max(0,t-now()))

def phase(pid,port,secs,out=None):
    def poll():
        for i in range(secs*4):
            until(t+i*.25)
            out['poll'].append(fetch(port,POLL[i%5],out['keys']))
    rows=[]
    a=(C.c_double*7)()
    t=now()
    for i in range(secs+1):
        until(t+i)
        if meter.read_sample(pid,a): raise OSError('proc_pid_rusage')
        rows.append([round(now()-t,6),*a])
        if not i and out is not None:
            threads=[threading.Thread(target=stream,args=(port,t,secs,out['frames'])),threading.Thread(target=poll)]
            for th in threads: th.start()
    if out is not None:
        for th in threads: th.join()
    return rows

def run(files,dest):
    data={'fields':FIELDS,'request_fields':['api','status','bytes','ms'],
          'frame_fields':['elapsed_s','type','line_bytes'],'builds':{},'runs':[]}
    for name,bin in files.items():
        data['builds'][name]={'sha256':hashlib.sha256(bin.read_bytes()).hexdigest(),'bytes':bin.stat().st_size,'start_ms':[]}
    for i in range(5):
        for name in list(files)[::(-1)**i]:
            with serve(files[name]) as (_,_,ms): data['builds'][name]['start_ms'].append(ms)
    print(data['builds'],flush=True)
    for name in ['net','rust','net','rust']:
        start_wall=time.time()
        r={'name':name,'poll':[],'frames':[],'keys':{}}
        with serve(files[name]) as (port,pid,_):
            time.sleep(5)
            r['idle']=phase(pid,port,20)
            r['active']=phase(pid,port,30,r)
            r['burst']=[fetch(port,BURST[i%3],r['keys']) for i in range(300)]
            time.sleep(5)
            r['post']=phase(pid,port,0)[0]
        r['wall_seconds']=time.time()-start_wall
        if not 60 <= r['wall_seconds'] <= 70 or any(abs(x[0]-i)>.25 for k in ('idle','active') for i,x in enumerate(r[k])):
            raise RuntimeError('Sampling interrupted. Repeat in a stable window.')
        data['runs'].append(r)
        dest.write_text(json.dumps(data,ensure_ascii=False,indent=1)+'\n')
        print(name,len(r['frames']),len(r['poll']),len(r['burst']),flush=True)

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as d:
        lib=d+'/meter.dylib'
        subprocess.run(['clang','-dynamiclib',str(Path(__file__).with_name('meter.c')),'-o',lib],check=True)
        meter=C.CDLL(lib)
        run(dict(zip(('net','rust'),[Path(p).resolve() for p in sys.argv[1:3]])),Path(sys.argv[3]))

"""Summarize measurements. Percentiles use nearest rank, median uses the two middle values for even n."""
from pathlib import Path
import json, math, statistics as S, collections
here=Path(__file__).resolve().parent
def read(f): return json.loads((here/f).read_text())
def phase(rows):
    a,b=rows[0],rows[-1]
    def rate(i): return (b[i]-a[i])/(b[0]-a[0])
    return dict(cpu_pct=100*rate(1),rss=S.mean(x[2] for x in rows[1:]),phys=S.mean(x[3] for x in rows[1:]),
                interrupt_s=rate(5),package_s=rate(4),mW=rate(6),MIPS=rate(7))
def latency(rows):
    xs=sorted(x[-1] for x in rows if x[1]==200)
    return dict(n=len(rows),errors=len(rows)-len(xs),p50=S.median(xs),p95=xs[math.ceil(.95*len(xs))-1],
                p99=xs[math.ceil(.99*len(xs))-1],bytes_median=S.median(x[2] for x in rows))
def avg(records):return {k:S.mean(r[k] for r in records) for k in records[0]}
def summarize():
    data=read('raw.json')
    assert sorted(r['name'] for r in data['runs'])==['net','net','rust','rust']
    summary={}
    for name,meta in data['builds'].items():
        rs=[r for r in data['runs'] if r['name']==name]
        v=summary[name]=dict(size=meta['bytes']/1048576,start=S.median(meta['start_ms']),post=S.mean(r['post'][2] for r in rs))
        for k in ('idle','active'):
            v[k+'_runs']=[phase(r[k]) for r in rs]
            v[k]=avg(v[k+'_runs'])
        for k in ('poll','burst'):
            rows=sum((r[k] for r in rs),[])
            v[k]=latency(rows)
            for path in sorted(set(x[0] for x in rows)):
                v[path]=latency([x for x in rows if x[0]==path])
        v['frames']=[dict(collections.Counter(x[1] for x in r['frames'])) for r in rs]
        if (here/'frames.json').exists() and all(len(v)==6 for v in read('frames.json').values()):
            for wait in [0,5]:
                f=[z for z in read('frames.json')[name] if z['wait_s']==wait]
                if len(f)==3:
                    v['sse_'+str(wait)]={k:S.median(x[k] for x in f) for k in ('first_state_ms','cpu_ms','total_ms')}
    summary['live']=phase(read('live.json')['samples'])
    return summary
if __name__=='__main__':
    s=summarize()
    (here/'summary.json').write_text(json.dumps(s,indent=2)+'\n')
    for k in s['net']:
        x,y=s['net'][k],s['rust'][k]
        if type(x)==dict:
            print(k,[(i,round(x[i],4),round(y[i],4),round(100*(y[i]/x[i]-1),1) if x[i] else '-') for i in x])
        else: print(k,x,y)
    print('live',s['live'])

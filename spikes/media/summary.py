import sys, json
for p in sys.argv[1:]:
    t = open(p).read()
    if 'REPORT' not in t: print(p, 'NO REPORT'); print(t[-1500:]); continue
    t = t[t.index('REPORT ')+7:]
    d = json.loads(t[:t.rindex('}')+1])
    d.pop('listener_tracks', None)
    print('==', p); print(json.dumps(d, indent=1))

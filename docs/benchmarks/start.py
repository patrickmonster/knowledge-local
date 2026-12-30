import runpy, tempfile, socket, time, subprocess, statistics
from pathlib import Path
smoke=runpy.run_path("scripts/smoke-clients.py")
with socket.socket() as s:
    assert s.connect_ex(('127.0.0.1',8765)) != 0
times=[]
for _ in range(5):
    with tempfile.TemporaryDirectory(dir='/private/tmp') as temp:
        root=Path(temp)
        data=root/'Library/Application Support/Knowledge Local'
        data.mkdir(parents=True)
        env=smoke['clean_environment'](root)
        start=time.perf_counter()
        with smoke['process']([smoke['BUNDLE']/'Contents/MacOS/knowledge-local','--background'],env,root,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL) as app:
            while time.perf_counter()-start<10:
                assert app.poll() is None
                if (data/'mcp.sock').exists() and (data/'mcp.key').exists():
                    with socket.socket() as sock:
                        if sock.connect_ex(('127.0.0.1',8765))==0:
                            times.append(round(1000*(time.perf_counter()-start)))
                            break
                time.sleep(.002)
            else:
                raise TimeoutError('앱 시작 시간 초과')
print(times,statistics.median(times))

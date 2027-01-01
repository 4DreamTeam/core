"""Process and origin isolation. All state lives in temporary user profiles."""
from contextlib import contextmanager
from pathlib import Path
from experiment import BIN, ENV, Client
from urllib.parse import urlsplit
import http.client,json,tempfile,subprocess,os

@contextmanager
def instance(root,name,profile):
    cmd=[os.getenv("TEST_4DT",BIN),'--sqlite',root/(name+'.sqlite')]
    env=dict(ENV, XDG_CONFIG_HOME=str(profile), HOME=str(profile))
    if not cmd[-1].exists():
        subprocess.run([*cmd,"project", "init", '--name',name],env=env,check=True,stdout=subprocess.DEVNULL)
    with subprocess.Popen([*cmd,'web'],env=env,stdout=subprocess.PIPE,text=True,cwd=root) as proc:
        try:
            address=urlsplit(proc.stdout.readline().strip())
            host=address.netloc
            token=address.fragment[6:]
            assert host.startswith('127.0.0.1:') and token
            build=None
            def request(path='',body=None,status=200,key=token):
                nonlocal build
                conn=http.client.HTTPConnection(host,timeout=10)
                headers={'Origin':'http://'+host,'Content-Type':'application/json'}
                if key:headers['Authorization']='Bearer '+key
                if build: headers['X-4dt-Build']=build
                conn.request('POST' if body is not None else 'GET','/api/v1/projects/local'+path,
                             json.dumps(body) if body is not None else None,headers)
                res=conn.getresponse()
                build=res.getheader('x-4dt-build')
                raw=res.read()
                conn.close()
                assert res.status==status,(path,res.status,status)
                return json.loads(raw)
            yield request,host,token,cmd,env
        finally:
            proc.terminate()

defaults=dict(theme='system',language='ru',dense=False)
choice=dict(theme='dark',language='en',dense=True)
with tempfile.TemporaryDirectory() as d:
    root=Path(d)
    a=root/'a'
    b=root/'b'
    with instance(root,'first',a) as (first,port,key,cmd,env):
        first(status=403,key=None)
        with Client(cmd,env) as agent:
            raw=agent.call('project_resume')
            assert raw["project"]["name"] == "first" and raw["work"] == []
            assert first('/resume') == raw
            print('PASS empty project Web/MCP parity', flush=True)
        with instance(root,'second',b) as (other,p2,k2,_,_):
            assert p2!=port
            first(status=403,key=k2)
            other(status=403,key=key)
            assert first('/resume')==raw
            assert first('/preferences')==other('/preferences')==defaults
            first('/preferences',choice|{'token':'invalid'},400)
            assert first('/preferences') == defaults
            first('/preferences',choice)
            assert other('/preferences')==defaults
            # Rapid navigation can drop the HTTP peer during transaction setup.
            for _ in range(8):
                for route in ('','/overview','/knowledge?view=catalog','/work'):
                    aborted=http.client.HTTPConnection(port,timeout=5)
                    aborted.request('GET','/api/v1/projects/local'+route,
                                    headers={'Authorization':'Bearer '+key})
                    aborted.close()
                assert first('/resume')==raw
            print('PASS 32 interrupted reads and subsequent SQLite transactions')
            first('/tabs',{},403,key=None)
            ticket=first('/tabs',{})['ticket']
            other('/tabs/redeem',dict(ticket=ticket),403,key=None)
            assert first('/tabs/redeem',dict(ticket=ticket),key=None)['token']==key
            first('/tabs/redeem',dict(ticket=ticket),403,key=None)
            pending=first('/tabs',{})['ticket']
    with instance(root,'first',a) as (again,_,new_key,cmd,env):
        # The OS may reuse a port. Sessions and tickets must still expire.
        assert new_key != key
        again(status=403,key=key)
        again('/tabs/redeem',dict(ticket=pending),403,key=None)
        assert again('/preferences')==choice
        assert again()['language']==raw['project']['language']
        files=[x for x in a.rglob('*') if x.is_file()]
        assert len(files)==1 and json.loads(files[0].read_text())==choice
    files[0].write_text('{"theme":"invalid"}')
    with instance(root,'first',a) as (again,*_):
        assert again('/preferences')==defaults
        again('/preferences',choice)
        assert again('/preferences')==choice
    blocked=root/'blocked'
    blocked.write_text('file')
    with instance(root,'first',blocked) as (req,*_):
        assert req('/preferences')==defaults
        req('/preferences',choice,503)
    print('PASS restart, preferences, denied storage, tabs and process isolation')

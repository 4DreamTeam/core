"""Run the standalone executable outside its source tree with a disposable project."""
from contextlib import contextmanager
import web_behavior
import argparse, http.client, json, re, subprocess, tempfile
from pathlib import Path
from urllib.parse import urlsplit
from experiment import BIN, ENV, Client, postgres, knowledge_ids


@contextmanager
def serve(cmd, env, empty):
    with subprocess.Popen([*cmd, 'web'], env=env, cwd=empty, stdout=subprocess.PIPE, text=True) as web:
        try:
            url = web.stdout.readline().strip()
            address = urlsplit(url)
            origin = 'http://' + address.netloc
            headers = {'Authorization': 'Bearer ' + address.fragment[6:], 'Origin': origin,
                       'Content-Type': 'application/json'}
            assert address.hostname == '127.0.0.1' and address.fragment.startswith('token=')
            def http_call(path, body=None, method=None, status=200, mime=None, **extra):
                con = http.client.HTTPConnection(address.netloc, timeout=15)
                con.request(method or ('GET' if body is None else 'POST'), path,
                            body if body is None or isinstance(body, bytes) else json.dumps(body), headers | extra)
                response = con.getresponse()
                raw = response.read()
                con.close()
                assert response.status in (status if isinstance(status, tuple) else (status,)), (
                    path, "expected", status, "received", response.status)
                if mime:
                    assert response.getheader('content-type') == mime, path
                headers['X-4dt-Build'] = response.getheader('x-4dt-build')
                return raw
            def api(path, *args, **kwargs):
                return json.loads(http_call('/api/v1/projects/local'+path, *args, **kwargs))
            yield url, http_call, api
        finally:
            web.terminate()


def check(cmd, env, *, assets=None, ui=None):
    with tempfile.TemporaryDirectory() as empty:
        env = dict(env, PATH=empty, XDG_CONFIG_HOME=empty, HOME=empty)
        subprocess.run([*cmd, "project", "init", '--name', 'UI test'], env=env, cwd=empty,
                       stdout=subprocess.DEVNULL, check=True)
        with serve(cmd, env, empty) as (url, http_call, api):
            http_call('/manifest.json', status=404)
            if assets:
                assets(http_call)
            html = http_call('/projects/local/knowledge/test').decode()
            assert '4dt-standalone-v1' in html and html == http_call('/projects/local').decode()
            for path in re.findall(r'(?:src|href)="(/[^"]+)"', html):
                assert http_call(path)
            for path in ['/licenses.txt', '/brand/icon.svg', '/brand/logo.svg']:
                assert http_call(path)
            api('', status=403, Authorization='wrong')
            http_call('/', status=403, Host='invalid')
            http_call('/', status=403, Origin='https://external.invalid')
            http_call('/api/v1/projects/other', status=404)
            api('/knowledge', {}, status=409, **{'X-4dt-Build':'old'})
            def preview(client):
                raw = client.call('project_resume')
                api('/resume?view=agent', status=400)
                assert api('/resume') == raw
                if ui:
                    ui.run(url, raw)
            with Client(cmd, env) as client:
                preview(client)
                data = dict(key='test', title='Web note', body='Hello', clientMutationId='create')
                created = api('/knowledge', data)
                assert created["key"] == "test" and created["version"] == 1 and not created["replayed"]
                assert api('/knowledge', data) == dict(created, replayed=True)
                note_id = knowledge_ids(cmd, env)["test"]
                assert client.call('knowledge_read', records=[dict(key='test')])['records'][0]['version'] == 1
                assert client.call('knowledge_update', key='test', expectedVersion=1,
                                   patch={'body':'MCP edit'}, clientMutationId='edit')['version'] == 2
                assert api('/knowledge/test?body=full')['body']['content'] == 'MCP edit'
                stale = api('/knowledge/test', dict(expectedVersion=1, patch={'body':'stale'},
                          clientMutationId='stale'), 'PATCH', 409)
                assert stale['error']['currentVersion'] == 2
                assert api('/knowledge/test?view=graph')['current']['version'] == 2
                assert api('/work', dict(title='UI task', clientMutationId='task'))['item'] == 1
                assert api('')['name'] == 'UI test'
                assert api('/overview')['project'] == client.call('project_resume')['project']
                task, = api('/work')['items']
                note, = api('/knowledge?view=root')['records']
                assert (task['item'], task['title'], task['status']) == (1, 'UI task', 'planned')
                assert (note['key'], note['title'], note['version']) == ('test', 'Web note', 2)
                revision, = api('/history')['items']
                assert revision['origin'] == 'init' and revision['version'] == 1
                assert api('/revision?version=1')['revision'] == revision
                activity = api('/activity?limit=1')
                assert activity['nextCursor'] and len(activity['items']) == 1
                assert activity['items'] == api('/activity')['items'][:1]
                assert [r['key'] for r in api('/search?scope=knowledge&q=note')['items']] == ['test']
                assert [r['item'] for r in api('/search?scope=work&q=task')['items']] == [1]
                assert api('/work/1')['card']['actions']['start']['allowed']
                assert 'actions' not in client.call('work_get', items=[dict(item=1)])['items'][0]['card']
                for path in ['/members', '/knowledge/test/publication', '/invitations']:
                    api(path, status=404)
                assert api('/work/1?read=%7B%22type%22%3A%22plan%22%7D')['plan']['version'] == 1
                api('', dict(expectedVersion=1, patch={'brief':'Shared via Web'},
                                    reason='Test', clientMutationId='ctx'), 'PATCH')
                assert client.call('project_resume')['project']['brief'] == 'Shared via Web'
                api('', dict(expectedVersion=2, patch={'importantKnowledge':[dict(key='test', position=0)]},
                                    reason='Pin', clientMutationId='pin'), 'PATCH')
                api('/knowledge', dict(key='other', title='Recent', clientMutationId='other'))
                assert api('/resume') == client.call('project_resume')
                assert api('/overview?view=counts') == {'work': {'counts': {'planned': 1}}}
                result = client.call('work_execute', item=1, expectedVersion=1, clientMutationId='submit', action=dict(type='submit', report=dict(type='new', result='Check', verification='OK', materials=[dict(type='knowledge', key='test')])))
                assert result.get('status') == 'review', result
                preview(client)
                overview = api('/overview')
                summary = client.call('project_resume')
                assert overview['work']['counts'] == summary['workSummary']
                assert overview['knowledge']['important'] == summary['project']['importantKnowledge']
                assert overview['knowledge']['recent'] == [dict(key='other', title='Recent', version=1)]
                assert overview['attention'] == dict(total=1, items=summary['work'])
                assert summary['work'][0]['attention'] == 'review_pending'
                assert summary['work'][0]['attentionReasons'] == [dict(type='review_pending')]
                if ui:
                    ui.contract.verify(api, lambda d: client.call('knowledge_create', **d))
                else:
                    web_behavior.conflicts(api, client, cmd)
                    web_behavior.project(api, client, cmd, env)
                    web_behavior.report_history(api, client, cmd, note_id)
            api('/storage/doctor', {}, status=403, Authorization='wrong')
            report = api('/storage/doctor', {})
            assert report['ok'] and report['schemaVersion'] == 8
            backup = api('/storage/backup', {})
            size = (Path(empty) / backup['file']).stat().st_size
            assert backup == dict(report, file=backup['file'], bytes=size)
            trial = api('/storage/verify', {})
            assert trial['rows'] > 0 and trial == dict(report, rows=trial['rows'])
            result = api('/storage/restore', {})
            assert result == dict(trial, file=result['file'])
            if ui:
                ui.run(url)
            print('PASS', cmd[1], 'embedded files, local access, Web/MCP, conflict, maintenance')
        if not ui:
            restored = [BIN, '--sqlite', Path(empty) / result['file']]
            for target in (cmd, restored):
                assert knowledge_ids(target, env)["test"] == note_id, "restored a different Knowledge identity"
                with serve(target, env, empty) as (_, _, api), Client(target, env) as client:
                    web_behavior.retry(api, client, note_id)
            print('PASS', cmd[1], 'cross-transport replay after restart and backup recovery')


def exercise(both=False, **options):
    with tempfile.TemporaryDirectory() as tmp:
        check([BIN, '--sqlite', Path(tmp)/'test.sqlite'], ENV, **options)
        if both:
            with postgres(Path(tmp)) as (cmd, env, _):
                check(cmd, env, **options)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--both', action='store_true', help='also test a disposable PostgreSQL instance')
    args = parser.parse_args()
    exercise(args.both)

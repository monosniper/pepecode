import json, os, sys, time
with open('starts', 'a') as starts:
    starts.write(str(os.getpid()) + '\n')
def send(message):
    body = json.dumps(dict(message, jsonrpc='2.0')).encode()
    sys.stdout.buffer.write(b'Content-Length: %d\r\n\r\n' % len(body) + body)
    sys.stdout.buffer.flush()
known, shaped = 0, False
while True:
    length = 0
    while (line := sys.stdin.buffer.readline().strip()):
        length = int(line.split(b':')[1])
    if not length:
        break
    message = json.loads(sys.stdin.buffer.read(length))
    method, params = message.get('method'), message.get('params', {})
    if method == 'initialize':
        send({'id': message['id'], 'result': {'capabilities': {'documentSymbolProvider': True, 'hoverProvider': True}}})
        send({'id': 1, 'method': 'workspace/configuration', 'params': {'items': [{}]}})
    elif method in ('textDocument/didOpen', 'textDocument/didChange'):
        doc = params['textDocument']
        text = doc['text'] if 'text' in doc else params['contentChanges'][0]['text']
        if 'умри' in text or doc['version'] <= known:
            sys.exit(1)
        known = doc['version']
        # Замечание приходит, когда остальные итоги уже забраны.
        time.sleep(0.1)
        zero = {'line': 0, 'character': 0}
        for version, said in ((doc['version'], text.strip()), (doc['version'] + 1, 'чужая версия')):
            send({'method': 'textDocument/publishDiagnostics', 'params': {
                'uri': doc['uri'], 'version': version,
                'diagnostics': [{'range': {'start': zero, 'end': zero}, 'message': said}]}})
    elif method == 'textDocument/hover':
        at = params['position']
        # Ответ приходит, когда вопрос уже отправлен и окно спит.
        time.sleep(0.1)
        said = 'место %d:%d' % (at['line'], at['character'])
        send({'id': message['id'], 'result': {'contents': said}})
    elif method == 'textDocument/documentSymbol' and not shaped:
        shaped = True
        part = {'kind': 5, 'range': {'start': zero, 'end': zero}, 'selectionRange': {'start': zero, 'end': zero}}
        inner = dict(part, name='внутри')
        send({'id': message['id'], 'result': [dict(part, name='снаружи', children=[inner])]})

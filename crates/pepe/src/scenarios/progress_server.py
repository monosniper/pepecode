import json, sys, time
def send(message):
    body = json.dumps(dict(message, jsonrpc='2.0')).encode()
    sys.stdout.buffer.write(b'Content-Length: %d\r\n\r\n' % len(body) + body)
    sys.stdout.buffer.flush()
def progress(**value):
    send({'method': '$/progress', 'params': {'token': 'scan', 'value': value}})
    # Каждый шаг доходит до строки состояния отдельно.
    time.sleep(0.2)
zero = {'line': 0, 'character': 0}
refused = False
while True:
    length = 0
    while (line := sys.stdin.buffer.readline().strip()):
        length = int(line.split(b':')[1])
    if not length:
        break
    message = json.loads(sys.stdin.buffer.read(length))
    method, params = message.get('method'), message.get('params', {})
    if method == 'initialize':
        send({'id': message['id'], 'result': {'capabilities': {'documentSymbolProvider': True, 'textDocumentSync': 1}}})
    elif method == 'textDocument/didOpen':
        text = params['textDocument']['text']
        send({'method': 'window/logMessage', 'params': {'type': 3, 'message': 'Authorization: Bearer Zx81secret'}})
        send({'method': 'window/logMessage', 'params': {'type': 3, 'message': text + ' ключ=Zx81secret-из-окружения'}})
        send({'method': 'window/logMessage', 'params': {'type': 1, 'message': 'https://имя-и-пароль:x@host/a.git'}})
        # Метку этой работы сервер не завёл, и показывать её нельзя.
        send({'method': '$/progress', 'params': {'token': 'own', 'value': {'kind': 'begin', 'title': 'Uncreated'}}})
        send({'id': 7, 'method': 'window/workDoneProgress/create', 'params': {'token': 'scan'}})
        progress(kind='begin', title='Indexing', percentage=0)
        progress(kind='report', message='3/10', percentage=30)
        progress(kind='end')
    elif method == 'textDocument/documentSymbol':
        if not refused:
            refused = True
            send({'id': message['id'], 'error': {'code': -32800, 'message': 'нет такого'}})
            send({'method': 'textDocument/publishDiagnostics', 'params': {'uri': params['textDocument']['uri'], 'diagnostics': []}})
        else:
            part = {'kind': 5, 'range': {'start': zero, 'end': zero}, 'selectionRange': {'start': zero, 'end': zero}}
            send({'id': message['id'], 'result': [dict(part, name='снаружи')]})
    elif method == 'workspace/didChangeWatchedFiles':
        if any(change['uri'].endswith('/b.py') for change in params['changes']):
            open('told', 'w').close()

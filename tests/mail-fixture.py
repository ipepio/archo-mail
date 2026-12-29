"""Ejercita IMAP/TLS, SMTP/STARTTLS, XOAUTH2 y TLS implícito en bucle local."""
import base64
import os
import socket
import ssl
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from pathlib import Path


MESSAGE = b'From: b@example.org\r\nSubject: Mensaje de prueba\r\n\r\nHola\r\n'


def listener():
    sock = socket.create_server(('127.0.0.1', 0))
    sock.settimeout(12)
    return sock


def imap_command(conn, stream, tag, cmd):
    if cmd.startswith((b'EXAMINE ', b'SELECT ')):
        conn.sendall(b'* 1 EXISTS\r\n* OK [UIDVALIDITY 13] stable\r\n')
    elif cmd.startswith(b'UID STORE '):
        assert cmd == b'UID STORE 71 +FLAGS.SILENT (\\Flagged)'
    elif cmd == b'UID FETCH 71 (UID FLAGS)':
        conn.sendall(b'* 1 FETCH (UID 71 FLAGS (\\Flagged))\r\n')
    elif cmd.startswith((b'FETCH ', b'UID FETCH ')):
        # La lista pide campos por su nombre y el principio del texto; abrir, el mensaje entero.
        if b'BODY.PEEK[]' in cmd:
            sections = [('BODY[]', MESSAGE)]
        else:
            assert b'BODY.PEEK[HEADER.FIELDS (FROM ' in cmd and b'BODY.PEEK[TEXT]<0.' in cmd
            header, text = MESSAGE.split(b'\r\n\r\n', 1)
            sections = [('BODY[HEADER.FIELDS (FROM SUBJECT)]', header + b'\r\n\r\n'), ('BODY[TEXT]<0>', text)]
        conn.sendall(f'* 1 FETCH (UID 71 FLAGS () RFC822.SIZE {len(MESSAGE)}'.encode())
        for name, data in sections:
            conn.sendall(f' {name} {{{len(data)}}}\r\n'.encode() + data)
        conn.sendall(b')\r\n')
    elif cmd == b'LOGOUT':
        conn.sendall(b'* BYE closing\r\n' + tag + b' OK logout\r\n')
        return False
    else:
        raise AssertionError('unexpected IMAP command')
    conn.sendall(tag + b' OK done\r\n')
    return True


def no_fallback(conn, stream, forbidden, quit_reply=None):
    conn.settimeout(2)
    try:
        for line in stream:
            upper = line.upper()
            assert not any(word in upper for word in forbidden), line
            if quit_reply and line.strip() == b'QUIT':
                conn.sendall(quit_reply)
    except OSError:
        pass


@contextmanager
def imap_session(sock, tls):
    client, _ = sock.accept()
    client.settimeout(5)
    with tls.wrap_socket(client, server_side=True) as conn, conn.makefile('rb') as stream:
        conn.sendall(b'* OK fixture\r\n')
        yield conn, stream


def read_command(stream):
    line = stream.readline()
    assert line, 'el cliente cerró la conexión antes de tiempo'
    return line.rstrip().split(b' ', 1)


def imap(sock, tls):
    # 1) Acceso rechazado: una conexión, un LOGIN y cierre.
    with imap_session(sock, tls) as (conn, stream):
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'LOGIN ')
        assert b'"ejemplo"' not in cmd
        conn.sendall(tag + b' NO denied\r\n')
        assert stream.readline() == b''

    # 2) inbox + read + change: una sola conexión y un solo LOGIN, con release al final.
    with imap_session(sock, tls) as (conn, stream):
        logins = examines = selects = 0
        logged_out = False
        while True:
            line = stream.readline()
            if not line:
                break
            tag, cmd = line.rstrip().split(b' ', 1)
            if cmd.startswith(b'LOGIN '):
                logins += 1
                assert logins == 1, 'inbox, read y change deben compartir un solo LOGIN'
                assert b'"ejemplo"' in cmd
                conn.sendall(tag + b' OK done\r\n')
            elif cmd.startswith(b'EXAMINE '):
                examines += 1
                assert imap_command(conn, stream, tag, cmd)
            elif cmd.startswith(b'SELECT '):
                selects += 1
                assert imap_command(conn, stream, tag, cmd)
            elif cmd == b'LOGOUT':
                assert imap_command(conn, stream, tag, cmd) is False
                logged_out = True
                break
            else:
                assert imap_command(conn, stream, tag, cmd)
        assert logins == 1, 'inbox, read y change deben usar una sola conexión y LOGIN'
        assert examines == 1, 'read no debe repetir EXAMINE sobre la sesión viva'
        assert selects == 1, 'change debe hacer SELECT una sola vez'
        assert logged_out, 'release debe enviar LOGOUT'

    # 3) Primera lectura tras release: el servidor corta la conexión sin LOGOUT.
    with imap_session(sock, tls) as (conn, stream):
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'LOGIN ') and b'"ejemplo"' in cmd
        conn.sendall(tag + b' OK done\r\n')
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'EXAMINE '), cmd
        assert imap_command(conn, stream, tag, cmd)
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'UID FETCH ') and b'BODY.PEEK[]' in cmd
        assert imap_command(conn, stream, tag, cmd)
        # Salir del contexto cierra el socket sin BYE ni LOGOUT.

    # 4) La lectura siguiente se recupera sola con exactamente un acceso nuevo.
    with imap_session(sock, tls) as (conn, stream):
        logins = 0
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'LOGIN ') and b'"ejemplo"' in cmd
        logins += 1
        conn.sendall(tag + b' OK done\r\n')
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'EXAMINE '), cmd
        assert imap_command(conn, stream, tag, cmd)
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'UID FETCH ') and b'BODY.PEEK[]' in cmd
        assert imap_command(conn, stream, tag, cmd)
        tag, cmd = read_command(stream)
        assert cmd == b'LOGOUT'
        assert imap_command(conn, stream, tag, cmd) is False
        assert logins == 1, 'la recuperación debe abrir un solo acceso nuevo'

    # 5) Lectura correcta y luego NO en una sesión reutilizada: sin segundo acceso.
    with imap_session(sock, tls) as (conn, stream):
        logins = 0
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'LOGIN ') and b'"ejemplo"' in cmd
        logins += 1
        conn.sendall(tag + b' OK done\r\n')
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'EXAMINE '), cmd
        assert imap_command(conn, stream, tag, cmd)
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'UID FETCH ') and b'BODY.PEEK[]' in cmd
        assert imap_command(conn, stream, tag, cmd)
        tag, cmd = read_command(stream)
        assert cmd.startswith(b'UID FETCH '), 'la lectura reutilizada debe omitir EXAMINE'
        conn.sendall(tag + b' NO denied\r\n')
        assert stream.readline() == b''
        assert logins == 1

    sock.settimeout(1)
    try:
        extra, _ = sock.accept()
    except (TimeoutError, socket.timeout):
        pass
    else:
        extra.close()
        raise AssertionError('conexión IMAP inesperada tras respuesta NO')


def imap_oauth(sock, tls):
    for token in (b'token-sintetico', b'token-rechazado'):
        client, _ = sock.accept()
        client.settimeout(5)
        with tls.wrap_socket(client, server_side=True) as conn, conn.makefile('rb') as stream:
            conn.sendall(b'* OK fixture\r\n')
            tag, cmd = stream.readline().rstrip().split(b' ', 1)
            assert cmd == b'AUTHENTICATE XOAUTH2'
            conn.sendall(b'+ \r\n')
            response = base64.b64decode(stream.readline().strip())
            assert response == b'user=a@example.org\x01auth=Bearer ' + token + b'\x01\x01'
            if token == b'token-rechazado':
                conn.sendall(tag + b' NO denied\r\n')
                no_fallback(conn, stream, (b'LOGIN', b'AUTHENTICATE'))
                continue
            conn.sendall(tag + b' OK authenticated\r\n')
            for line in stream:
                tag, cmd = line.rstrip().split(b' ', 1)
                assert not cmd.upper().startswith((b'LOGIN', b'AUTHENTICATE'))
                if not imap_command(conn, stream, tag, cmd):
                    break


def smtp_delivery(conn, stream, reject=False):
    assert stream.readline().startswith(b'MAIL FROM:<a@example.org>')
    conn.sendall(b'250 OK\r\n')
    recipient = b'rechazado' if reject else b'b'
    assert stream.readline().startswith(b'RCPT TO:<' + recipient + b'@example.org>')
    if reject:
        conn.sendall(b'550 denied\r\n')
        return
    conn.sendall(b'250 OK\r\n')
    assert stream.readline() == b'DATA\r\n'
    conn.sendall(b'354 go ahead\r\n')
    data = bytearray()
    for line in stream:
        if line == b'.\r\n':
            break
        data.extend(line)
    assert b'Subject: Respuesta' in data and b'Recibido' in data
    conn.sendall(b'250 accepted\r\n')


def smtp(sock, tls):
    for reject in (False, True):
        client, _ = sock.accept()
        client.settimeout(5)
        with client.makefile('rb') as stream:
            client.sendall(b'220 localhost fixture\r\n')
            assert stream.readline().startswith(b'EHLO ')
            client.sendall(b'250-localhost\r\n250 STARTTLS\r\n')
            assert stream.readline() == b'STARTTLS\r\n'
            client.sendall(b'220 go ahead\r\n')
        with tls.wrap_socket(client, server_side=True) as conn, conn.makefile('rb') as stream:
            assert stream.readline().startswith(b'EHLO ')
            conn.sendall(b'250-localhost\r\n250 AUTH PLAIN\r\n')
            assert stream.readline().strip() == b'AUTH PLAIN ' + base64.b64encode(b'\0a@example.org\0ejemplo')
            conn.sendall(b'235 OK\r\n')
            smtp_delivery(conn, stream, reject)


def smtp_oauth(sock, tls):
    for token in (b'token-sintetico', b'token-rechazado'):
        client, _ = sock.accept()
        client.settimeout(5)
        with client.makefile('rb') as stream:
            client.sendall(b'220 localhost fixture\r\n')
            assert stream.readline().startswith(b'EHLO ')
            client.sendall(b'250-localhost\r\n250 STARTTLS\r\n')
            assert stream.readline() == b'STARTTLS\r\n'
            client.sendall(b'220 go ahead\r\n')
        with tls.wrap_socket(client, server_side=True) as conn, conn.makefile('rb') as stream:
            assert stream.readline().startswith(b'EHLO ')
            conn.sendall(b'250-localhost\r\n250 AUTH XOAUTH2 PLAIN LOGIN\r\n')
            line = stream.readline().strip()
            prefix = b'AUTH XOAUTH2 '
            assert line.startswith(prefix)
            response = base64.b64decode(line[len(prefix):])
            assert response == b'user=a@example.org\x01auth=Bearer ' + token + b'\x01\x01'
            if token == b'token-rechazado':
                conn.sendall(b'535 5.7.8 denied\r\n')
                no_fallback(conn, stream, (b'AUTH ',), b'221 bye\r\n')
                continue
            conn.sendall(b'235 OK\r\n')
            smtp_delivery(conn, stream)


def smtp_implicit(sock, tls):
    # Sin PEM local, con PEM local y con un nombre que no coincide con el certificado.
    for success in (False, True, False):
        client, _ = sock.accept()
        client.settimeout(5)
        try:
            conn = tls.wrap_socket(client, server_side=True)
        except ssl.SSLError:
            client.close()
            if success:
                raise
            continue
        with conn, conn.makefile('rb') as stream:
            assert success, 'el cliente aceptó un certificado no confiable o un nombre incorrecto'
            conn.sendall(b'220 localhost fixture\r\n')
            assert stream.readline().startswith(b'EHLO ')
            conn.sendall(b'250-localhost\r\n250 AUTH PLAIN\r\n')
            assert stream.readline().strip() == b'AUTH PLAIN ' + base64.b64encode(b'\0a@example.org\0ejemplo')
            conn.sendall(b'235 OK\r\n')
            smtp_delivery(conn, stream)


def main():
    repo = Path(__file__).resolve().parents[1]
    cargo = ['cargo', 'test', '--offline', '--locked', '-p', 'archo-post', '--test', 'tls']
    subprocess.run(cargo + ['--no-run'], cwd=repo, check=True)
    with tempfile.TemporaryDirectory() as tmp:
        cert, key = Path(tmp) / 'cert.pem', Path(tmp) / 'key.pem'
        subprocess.run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-noenc', '-days', '1',
                        '-subj', '/CN=fixture.invalid', '-addext', 'subjectAltName=IP:127.0.0.1',
                        '-keyout', str(key), '-out', str(cert)], check=True, stderr=subprocess.DEVNULL)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(cert, key)
        # Fase 1: contraseña + STARTTLS confiando por SSL_CERT_FILE del subproceso.
        with listener() as inbox, listener() as outbox:
            env = dict(os.environ, SSL_CERT_FILE=str(cert),
                       ARCHO_TEST_IMAP=str(inbox.getsockname()[1]),
                       ARCHO_TEST_SMTP=str(outbox.getsockname()[1]))
            with ThreadPoolExecutor(max_workers=2) as pool:
                tasks = [pool.submit(imap, inbox, tls), pool.submit(smtp, outbox, tls)]
                result = subprocess.run(cargo + ['--', '--ignored', '--exact', 'local_mail'],
                                        cwd=repo, env=env, timeout=30)
                for task in tasks:
                    task.result()
                result.check_returncode()
        # Fase 2: sin confianza del host; solo el PEM local de la cuenta.
        env = {k: v for k, v in os.environ.items()
               if k not in ('SSL_CERT_FILE', 'SSL_CERT_DIR')}
        env['ARCHO_TEST_CERT'] = str(cert)
        with listener() as oauth_inbox, listener() as oauth_outbox, listener() as implicit:
            env.update(
                ARCHO_TEST_OAUTH_IMAP=str(oauth_inbox.getsockname()[1]),
                ARCHO_TEST_OAUTH_SMTP=str(oauth_outbox.getsockname()[1]),
                ARCHO_TEST_IMPLICIT_SMTP=str(implicit.getsockname()[1]),
            )
            with ThreadPoolExecutor(max_workers=3) as pool:
                tasks = [
                    pool.submit(imap_oauth, oauth_inbox, tls),
                    pool.submit(smtp_oauth, oauth_outbox, tls),
                    pool.submit(smtp_implicit, implicit, tls),
                ]
                result = subprocess.run(cargo + ['--', '--ignored', '--skip', 'local_mail'],
                                        cwd=repo, env=env, timeout=30)
                for task in tasks:
                    task.result()
                result.check_returncode()


if __name__ == '__main__':
    main()

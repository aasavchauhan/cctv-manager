"""A pretend CP PLUS camera for testing: https ONVIF settings and encrypted-only video, both with a digest login.

usage: fake_camera.py CERT KEY VIDEO.h264 [--plain] [--http PORT] [--rtsp PORT]
Prints one JSON line per event, so a test can check what the app really sent.
"""
import argparse, base64, hashlib, json, os, re, select, socket, ssl, struct, sys, threading, time, urllib.parse
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

a = argparse.ArgumentParser()
a.add_argument('cert'); a.add_argument('key'); a.add_argument('video')
a.add_argument('--plain', action='store_true'); a.add_argument('--http', type=int, default=8443); a.add_argument('--rtsp', type=int, default=8554)
a.add_argument('--host', default='127.0.0.1'); a.add_argument('--model', default='CP-UNC-TA21L3B-LQ'); a.add_argument('--channels', type=int, default=1); a.add_argument('--more', nargs='*', default=[], help='videos for channel 2, 3 and so on, in the same format as the first'); a.add_argument('--open-settings', type=int, help='answer settings questions only on this port, without encryption, and never on the encrypted one'); a.add_argument('--strict', action='store_true', help='like older recorders: every login question may be answered only once, and the history cannot be filtered'); a.add_argument('--other-cert', nargs=2); a.add_argument('--people', action='store_true', help='start with some family accounts')
A = a.parse_args()
USER, PASS, REALM = 'admin', 'p@ss w/rd#1', 'Login to 0123456789ABCDEF'
lock = threading.Lock()


def say(kind, **k):
    with lock:
        print(json.dumps({'event': kind, **k}), flush=True)


ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); ctx.load_cert_chain(*(A.other_cert or (A.cert, A.key)))
md5 = lambda s: hashlib.md5(s.encode()).hexdigest()

# name: (password, group, memo)
PEOPLE = {USER: (PASS, 'admin', "admin 's account")}
day = lambda n: time.strftime('%Y-%m-%d ', time.localtime(time.time() - n * 86400))
LOGINS = [(day(2) + '21:05:10', USER), (day(1) + '08:30:00', USER), (day(1) + '08:30:04', USER)]
if A.people:
    PEOPLE.update({'cm_mom4': ('Mom-Test-123', 'user', 'Mom'), 'cm_ravi2': ('Ravi-Test-123', 'user', 'Ravi')})
    LOGINS += [(day(1) + '19:42:00', 'cm_mom4'), (day(0) + '00:05:00', 'cm_mom4'), (day(3) + '13:20:00', 'cm_ravi2')]


seen, used = set(), set()


def why(header):
    return 'stale' if re.search(r'nonce="([^"]+)"', header).group(1) in used else 'refused'


def good(header, method, nonces):
    f = dict((k, x or y) for k, x, y in re.findall(r'(\w+)=(?:"([^"]*)"|([^\s,]+))', header))
    who = f.get('username')
    if f.get('nonce') not in nonces or who not in PEOPLE:
        return False
    a1, a2 = md5(f'{who}:{REALM}:{PEOPLE[who][0]}'), md5(f'{method}:{f.get("uri")}')
    want = md5(f'{a1}:{f["nonce"]}:{f["nc"]}:{f["cnonce"]}:auth:{a2}') if 'qop' in f else md5(f'{a1}:{f["nonce"]}:{a2}')
    if want != f.get('response') or 'qop' in f and (f['nonce'], f['nc'], f['cnonce']) in seen: return False
    seen.add((f['nonce'], f.get('nc'), f.get('cnonce')))
    if A.strict and method in ('GET', 'POST'): nonces.discard(f['nonce']); used.add(f['nonce'])
    LOGINS.append((time.strftime('%Y-%m-%d %H:%M:%S'), who))
    return who


NSS = ('xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:tt="http://www.onvif.org/ver10/schema" xmlns:tds="http://www.onvif.org/ver10/device/wsdl" '
       'xmlns:tr2="http://www.onvif.org/ver20/media/wsdl" xmlns:timg="http://www.onvif.org/ver20/imaging/wsdl" xmlns:ter="http://www.onvif.org/ver10/error"')
st = {'Brightness': '50', 'ColorSaturation': '50', 'Contrast': '50', 'Sharpness': '50', 'IrCutFilter': 'AUTO', 'WDR': 'OFF', 'WDRL': '50', 'BLC': 'OFF', 'BLCL': '50',
      'enc': {}, 'osd1': 'FRONT GATE', 'net': {'dhcp': 'false', 'ip': A.host, 'prefix': '24', 'gw': '192.168.0.1', 'dns': ['8.8.8.8', '1.1.1.1']},
      'clock': {'type': 'Manual', 'gap': -754.0, 'tz': 'IST-5:30', 'ntp': 'pool.ntp.org'}}
for c in range(A.channels):
    st['enc'][f'V{c}_0'] = dict(codec='H265', w='1920', h='1080', fps='20', rate='2048', gov='40', profile='Main', q='4')
    st['enc'][f'V{c}_1'] = dict(codec='H264', w='704', h='576', fps='15', rate='512', gov='30', profile='Main', q='4')
nonces = set()
CONFIG = {f'Encode[{c}].{f}[{i}].AudioEnable': 'true' for c in range(A.channels) for f, n in (('MainFormat', 3), ('ExtraFormat', 1)) for i in range(n)} | {f'AudioInputVolume[{c}]': '50' for c in range(A.channels)}
opened = {'device': {'GetSystemDateAndTime', 'GetServices'}}


def enc_xml(t, tag):
    e = st['enc'][t]
    return (f'<tr2:{tag} token="{t}" GovLength="{e["gov"]}" Profile="{e["profile"]}"><tt:Name>{t}</tt:Name><tt:UseCount>1</tt:UseCount><tt:Encoding>{e["codec"]}</tt:Encoding>'
            f'<tt:Resolution><tt:Width>{e["w"]}</tt:Width><tt:Height>{e["h"]}</tt:Height></tt:Resolution><tt:RateControl ConstantBitRate="true"><tt:FrameRateLimit>{e["fps"]}</tt:FrameRateLimit>'
            f'<tt:BitrateLimit>{e["rate"]}</tt:BitrateLimit></tt:RateControl><tt:Multicast><tt:Address><tt:Type>IPv4</tt:Type><tt:IPv4Address>224.1.2.4</tt:IPv4Address></tt:Address>'
            f'<tt:Port>40000</tt:Port><tt:TTL>64</tt:TTL><tt:AutoStart>false</tt:AutoStart></tt:Multicast><tt:Quality>{e["q"]}</tt:Quality></tr2:{tag}>')


def g(body, name, default=None):
    m = re.search(rf'<(?:\w+:)?{name}(?:\s[^>]*)?>([^<]*)</', body)
    return m.group(1) if m else default


class Refuse(Exception):
    pass


def answer(op, b):
    rng = lambda n: f'<tt:{n}><tt:Min>0</tt:Min><tt:Max>100</tt:Max></tt:{n}>'
    if op == 'GetSystemDateAndTime':
        n, c = datetime.fromtimestamp(time.time() + st['clock']['gap'], timezone.utc), st['clock']
        return (f'<tds:SystemDateAndTime><tt:DateTimeType>{c["type"]}</tt:DateTimeType><tt:DaylightSavings>false</tt:DaylightSavings><tt:TimeZone><tt:TZ>{c["tz"]}</tt:TZ></tt:TimeZone>'
                f'<tt:UTCDateTime><tt:Time><tt:Hour>{n.hour}</tt:Hour><tt:Minute>{n.minute}</tt:Minute><tt:Second>{n.second}</tt:Second></tt:Time>'
                f'<tt:Date><tt:Year>{n.year}</tt:Year><tt:Month>{n.month}</tt:Month><tt:Day>{n.day}</tt:Day></tt:Date></tt:UTCDateTime></tds:SystemDateAndTime>')
    if op == 'GetServices':
        return ''.join(f'<tds:Service><tds:Namespace>http://www.onvif.org/{ns}</tds:Namespace><tds:XAddr>https://{A.host}/onvif/{p}</tds:XAddr></tds:Service>' for ns, p in
                       (('ver10/device/wsdl', 'device_service'), ('ver20/imaging/wsdl', 'imaging_service'), ('ver20/media/wsdl', 'media2_service')))
    if op == 'GetDeviceInformation':
        return f'<tds:Manufacturer>CPPLUS</tds:Manufacturer><tds:Model>{A.model}</tds:Model><tds:FirmwareVersion>1.000.TEST</tds:FirmwareVersion><tds:SerialNumber>SIM0001</tds:SerialNumber><tds:HardwareId>1.0</tds:HardwareId>'
    if op == 'GetProfiles':
        return ''.join(f'<tr2:Profiles token="P{c}_{s}"><tr2:Name>p</tr2:Name><tr2:Configurations><tr2:VideoSource token="VS{c}"><tt:SourceToken>S{c}</tt:SourceToken></tr2:VideoSource>'
                       + enc_xml(f'V{c}_{s}', 'VideoEncoder') + '</tr2:Configurations></tr2:Profiles>' for c in range(A.channels) for s in (0, 1))
    if op == 'GetStreamUri':
        c, s = g(b, 'ProfileToken')[1:].split('_')
        return f'<tr2:Uri>rtsp://{A.host}:{A.rtsp}/cam/realmonitor?channel={int(c) + 1}&amp;subtype={s}&amp;unicast=true&amp;proto=Onvif</tr2:Uri>'
    if op == 'GetImagingSettings':
        return ('<timg:ImagingSettings>'
                f'<tt:BacklightCompensation><tt:Mode>{st["BLC"]}</tt:Mode><tt:Level>{st["BLCL"]}</tt:Level></tt:BacklightCompensation>'
                + ''.join(f'<tt:{k}>{st[k]}</tt:{k}>' for k in ('Brightness', 'ColorSaturation', 'Contrast', 'IrCutFilter', 'Sharpness'))
                + f'<tt:WideDynamicRange><tt:Mode>{st["WDR"]}</tt:Mode><tt:Level>{st["WDRL"]}</tt:Level></tt:WideDynamicRange></timg:ImagingSettings>')
    if op == 'GetOptions':
        lvl = '<tt:Mode>OFF</tt:Mode><tt:Mode>ON</tt:Mode><tt:Level><tt:Min>0</tt:Min><tt:Max>100</tt:Max></tt:Level>'
        return (f'<timg:ImagingOptions><tt:BacklightCompensation>{lvl}</tt:BacklightCompensation>' + rng('Brightness') + rng('ColorSaturation') + rng('Contrast')
                + ''.join(f'<tt:IrCutFilterModes>{m}</tt:IrCutFilterModes>' for m in ('ON', 'OFF', 'AUTO')) + rng('Sharpness') + f'<tt:WideDynamicRange>{lvl}</tt:WideDynamicRange></timg:ImagingOptions>')
    if op == 'SetImagingSettings':
        for k in ('Brightness', 'ColorSaturation', 'Contrast', 'Sharpness', 'IrCutFilter'):
            v = g(b, k)
            if v is not None:
                if k != 'IrCutFilter' and not 0 <= float(v) <= 100:
                    raise Refuse('Settings invalid')
                st[k] = v
        for k, n in (('WDR', 'WideDynamicRange'), ('BLC', 'BacklightCompensation')):
            m = re.search(rf'<tt:{n}>(.*?)</tt:{n}>', b)
            if m:
                st[k], st[k + 'L'] = g(m.group(1), 'Mode'), g(m.group(1), 'Level', st[k + 'L'])
        return ''
    if op == 'GetVideoEncoderConfigurations':
        return enc_xml(g(b, 'ConfigurationToken'), 'Configurations')
    if op == 'GetVideoEncoderConfigurationOptions':
        main = g(b, 'ConfigurationToken').endswith('_0')
        sizes = ((1920, 1080), (1280, 720), (2304, 1296)) if main else ((640, 360), (704, 576))
        return ''.join(f'<tr2:Options GovLengthRange="1 150" FrameRatesSupported="25 20 15 10 5 1" ProfilesSupported="{p}"><tt:Encoding>{c}</tt:Encoding><tt:QualityRange><tt:Min>1</tt:Min><tt:Max>6</tt:Max></tt:QualityRange>'
                       + ''.join(f'<tt:ResolutionsAvailable><tt:Width>{w}</tt:Width><tt:Height>{h}</tt:Height></tt:ResolutionsAvailable>' for w, h in sizes)
                       + '<tt:BitrateRange><tt:Min>128</tt:Min><tt:Max>6144</tt:Max></tt:BitrateRange></tr2:Options>' for c, p in (('H264', 'Baseline Main High'), ('H265', 'Main')))
    if op == 'SetVideoEncoderConfiguration':
        m = re.search(r'<tr2:Configuration ([^>]*)>', b)
        at = dict(re.findall(r'(\w+)="([^"]*)"', m.group(1))); e = st['enc'][at['token']]
        if g(b, 'Encoding') == 'H265' and at['Profile'] != 'Main':
            raise Refuse('Profile does not fit this format')
        if '<tt:Multicast>' not in b:
            raise Refuse('Multicast missing')
        e.update(codec=g(b, 'Encoding'), w=g(b, 'Width'), h=g(b, 'Height'), fps=g(b, 'FrameRateLimit'), rate=g(b, 'BitrateLimit'), gov=at['GovLength'], profile=at['Profile'])
        return ''
    if op == 'GetOSDs':
        pos = '<tt:Position><tt:Type>Custom</tt:Type><tt:Pos x="-0.9" y="0.9"/></tt:Position>'
        return (f'<tr2:OSDs token="OSD_T"><tt:VideoSourceConfigurationToken>VS0</tt:VideoSourceConfigurationToken><tt:Type>Text</tt:Type>{pos}<tt:TextString><tt:Type>DateAndTime</tt:Type><tt:DateFormat>yyyy-MM-dd</tt:DateFormat><tt:TimeFormat>HH:mm:ss</tt:TimeFormat></tt:TextString></tr2:OSDs>'
                f'<tr2:OSDs token="OSD_1"><tt:VideoSourceConfigurationToken>VS0</tt:VideoSourceConfigurationToken><tt:Type>Text</tt:Type>{pos}<tt:TextString><tt:Type>Plain</tt:Type><tt:PlainText>{st["osd1"]}</tt:PlainText></tt:TextString></tr2:OSDs>')
    if op == 'SetOSD':
        if 'x="-0.9"' not in b:
            raise Refuse('Position lost')
        st['osd1'] = g(b, 'PlainText'); return ''
    n = st['net']
    if op == 'GetNetworkInterfaces':
        return (f'<tds:NetworkInterfaces token="eth0"><tt:Enabled>true</tt:Enabled><tt:Info><tt:Name>eth0</tt:Name><tt:HwAddress>02:00:00:00:00:01</tt:HwAddress></tt:Info><tt:IPv4><tt:Enabled>true</tt:Enabled><tt:Config>'
                f'<tt:Manual><tt:Address>{n["ip"]}</tt:Address><tt:PrefixLength>{n["prefix"]}</tt:PrefixLength></tt:Manual><tt:DHCP>{n["dhcp"]}</tt:DHCP></tt:Config></tt:IPv4></tds:NetworkInterfaces>')
    if op == 'GetNetworkDefaultGateway':
        return f'<tds:NetworkGateway><tt:IPv4Address>{n["gw"]}</tt:IPv4Address></tds:NetworkGateway>'
    if op == 'GetDNS':
        return '<tds:DNSInformation><tt:FromDHCP>false</tt:FromDHCP>' + ''.join(f'<tt:DNSManual><tt:Type>IPv4</tt:Type><tt:IPv4Address>{d}</tt:IPv4Address></tt:DNSManual>' for d in n['dns']) + '</tds:DNSInformation>'
    if op == 'SetNetworkDefaultGateway':
        n['gw'] = g(b, 'IPv4Address'); return ''
    if op == 'SetDNS':
        n['dns'] = re.findall(r'<tt:IPv4Address>([^<]+)<', b); return ''
    if op == 'SetNetworkInterfaces':
        n['dhcp'] = g(b, 'DHCP')
        if n['dhcp'] == 'false':
            n['ip'], n['prefix'] = g(b, 'Address'), g(b, 'PrefixLength')
        return '<tds:RebootNeeded>false</tds:RebootNeeded>'
    if op == 'GetNTP':
        return f'<tds:NTPInformation><tt:FromDHCP>false</tt:FromDHCP><tt:NTPManual><tt:Type>DNS</tt:Type><tt:DNSname>{st["clock"]["ntp"]}</tt:DNSname></tt:NTPManual></tds:NTPInformation>'
    if op == 'SetNTP':
        st['clock']['ntp'] = g(b, 'DNSname') or g(b, 'IPv4Address'); return ''
    if op == 'SetSystemDateAndTime':
        c = st['clock']; c['type'], c['tz'] = g(b, 'DateTimeType'), g(b, 'TZ', c['tz'])
        if c['type'] == 'Manual':
            v = [int(g(b, k)) for k in ('Year', 'Month', 'Day', 'Hour', 'Minute', 'Second')]
            c['gap'] = datetime(*v, tzinfo=timezone.utc).timestamp() - time.time()
        else:
            c['gap'] = 0
        return ''
    if op == 'SystemReboot':
        return '<tds:Message>Rebooting</tds:Message>'
    raise Refuse('ActionNotSupported')


class H(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    log_message = lambda *_: None

    def reply(self, code, xml, extra=()):
        d = f'<?xml version="1.0" encoding="utf-8" standalone="yes" ?><s:Envelope {NSS}><s:Header></s:Header><s:Body>{xml}</s:Body></s:Envelope>'.encode()
        self.send_response(code); self.send_header('Content-Type', 'application/soap+xml; charset=utf-8'); self.send_header('Content-Length', str(len(d)))
        for k, v in extra: self.send_header(k, v)
        self.end_headers(); self.wfile.write(d)

    def do_GET(self):
        h = self.headers.get('Authorization')
        def plain(code, t='', extra=()):
            d = t.encode(); self.send_response(code); self.send_header('Content-Type', 'text/plain'); self.send_header('Content-Length', str(len(d)))
            for k, v in extra: self.send_header(k, v)
            self.end_headers(); self.wfile.write(d)
        if A.channels == 1 and 'configManager' not in self.path: return plain(404)
        who = h and good(h, 'GET', nonces)
        if not who:
            if h: say(why(h), where='recordings')
            n = os.urandom(16).hex(); nonces.add(n)
            return plain(401, '', [('WWW-Authenticate', f'Digest realm="{REALM}", qop="auth", nonce="{n}", opaque="abc"')])
        act = re.search(r'action=([\w.]+)', self.path).group(1)
        q = dict(urllib.parse.parse_qsl(self.path.split('?', 1)[1]))
        rows = lambda t, l: ''.join(f'{t}[{i}].{k}={v}\r\n' for i, r in enumerate(l) for k, v in r.items())
        if act in ('addUser', 'deleteUser', 'getUserInfoAll', 'getActiveUserAll', 'startFind') and PEOPLE[who][1] != 'admin': return plain(403)
        if act == 'getUserInfoAll': return plain(200, rows('users', [dict(Group=g, Id=i + 1, Memo=m, Name=n, Reserved=str(n == USER).lower(), Sharable='true') for i, (n, (_, g, m)) in enumerate(PEOPLE.items())]))
        if act == 'getActiveUserAll': return plain(200, rows('users', [dict(Group=PEOPLE[n][1], Id=i, Name=n) for i, n in enumerate({USER} | {n for t, n in LOGINS if n in PEOPLE and t > time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(time.time() - 60))})]))
        if act == 'addUser':
            say('add_user', name=q['user.Name'], group=q['user.Group'], memo=q.get('user.Memo'))
            if q['user.Name'] in PEOPLE or len(q['user.Password']) < 8: return plain(400, 'Error\r\nBad Request!\r\n')
            PEOPLE[q['user.Name']] = (q['user.Password'], q['user.Group'], q.get('user.Memo', '')); return plain(200, 'OK\r\n')
        if act == 'deleteUser': say('delete_user', name=q['name']); PEOPLE.pop(q['name']); return plain(200, 'OK\r\n')
        if act == 'startFind':
            H.logs = [dict(RecNo=i, Time=t, Type='LogIn', User=u) for i, (t, u) in enumerate(sorted(LOGINS)) if q['condition.StartTime'] <= t <= q['condition.EndTime']]
            if q.get('condition.Type') == 'Account' and A.strict: return plain(400, 'Error\r\nBad Request!\r\n')
            if not H.logs: return plain(200, 'token=0\r\ncount=0\r\n')
            if 'condition.Type' not in q: H.logs += [dict(RecNo=i, Time=day(0) + '00:00:02', Type='SaveConfig', User=USER) for i in range(20000, 20450)]
            H.logs += [dict(RecNo=99999, Time=day(0) + '00:00:01', Type='LogOut', User=USER)]
            return plain(200, f'token=46878\r\ncount={len(H.logs)}\r\n')
        if act == 'doFind': part, H.logs = H.logs[:100], H.logs[100:]; return plain(200, f'found={len(part)}\r\n' + rows('items', part))
        if act == 'setConfig':
            for k, v in q.items():
                if k in CONFIG: CONFIG[k] = v; say('set', key=k, value=v)
                elif k != 'action': return plain(400, 'Error\r\nBad Request!\r\n')
            return plain(200, 'OK\r\n')
        if act == 'getConfig' and q['name'] != 'ChannelTitle': return plain(200, ''.join(f'table.{k}={v}\r\n' for k, v in CONFIG.items() if k.startswith(q['name'])))
        if act == 'getConfig': return plain(200, ''.join(f'table.ChannelTitle[{i}].Name={n}\r\n' for i, n in enumerate(['Gate', 'Shop', 'Back yard', 'Stairs'][:A.channels])))
        if act == 'factory.create': return plain(200, 'result=12345\r\n')
        if act == 'findFile':
            H.day = re.search(r'StartTime=(\d+-\d+-\d+)', self.path).group(1); return plain(200, 'OK\r\n')
        if act == 'findNextFile':
            t = [('00:00:00', '03:10:00', 'Timing'), ('03:10:00', '03:14:30', 'Event'), ('03:14:30', '09:00:00', 'Timing'), ('11:30:00', '16:45:10', 'Timing'), ('16:45:10', '16:47:00', 'Event'), ('16:47:00', '20:20:00', 'Timing')]
            return plain(200, f'found={len(t)}\r\n' + ''.join(f'items[{i}].Channel=0\r\nitems[{i}].StartTime={H.day} {a}\r\nitems[{i}].EndTime={H.day} {b}\r\nitems[{i}].Flags[0]={f}\r\n' for i, (a, b, f) in enumerate(t)))
        if act in ('close', 'destroy'): say('find_' + act)
        plain(200, 'OK\r\n')

    def do_POST(self):
        b = self.rfile.read(int(self.headers['Content-Length'])).decode()
        op = re.search(r'Body[^>]*><(?:\w+:)?(\w+)', b).group(1)
        if op not in opened['device']:
            h = self.headers.get('Authorization')
            if not h or not good(h, 'POST', nonces):
                if h: say(why(h), where='settings')
                n = os.urandom(16).hex(); nonces.add(n)
                return self.reply(401, '', [('WWW-Authenticate', f'Digest realm="{REALM}", qop="auth", algorithm="MD5", nonce="{n}", opaque="", stale="false"')])
        try:
            r = answer(op, b)
        except Refuse as e:
            say('fault', op=op, why=str(e))
            return self.reply(400, f'<s:Fault><s:Code><s:Value>s:Sender</s:Value><s:Subcode><s:Value>ter:{"ActionNotSupported" if "NotSupported" in str(e) else "InvalidArgVal"}</s:Value></s:Subcode></s:Code><s:Reason><s:Text>{e}</s:Text></s:Reason></s:Fault>')
        if op.startswith('Set') or op == 'SystemReboot':
            say('set', op=op, body=re.sub(r'\s*xmlns:\w+="[^"]*"', '', re.search(r'Body>(.*)</s:Body', b, re.S).group(1)))
        ns = 'timg' if 'imaging' in self.path else 'tr2' if 'media2' in self.path else 'tds'
        self.reply(200, f'<{ns}:{op}Response>{r}</{ns}:{op}Response>')


def nals(path):
    return [x.rstrip(b'\0') for x in re.split(rb'\x00\x00\x01', open(path, 'rb').read()) if x.strip(b'\0')]


NALS = [nals(f) for f in [A.video, *A.more]]
HEVC = A.video.endswith('.h265')
KIND = (lambda n: n[0] >> 1 & 63) if HEVC else (lambda n: n[0] & 31)
HEADS = [{k: next(n for n in x if KIND(n) == k) for k in ((32, 33, 34) if HEVC else (7, 8))} for x in NALS]
scene = lambda uri: min(int(re.search(r'channel=(\d+)', uri).group(1)), len(NALS)) - 1
is_picture = (lambda n: KIND(n) < 32) if HEVC else (lambda n: KIND(n) in (1, 5))


def sound_loop(c, stop):
    """A quiet A-law tone, 50 packets a second."""
    seq, ts, due = 1, 5000, time.time()
    try:
        while not stop.is_set():
            seq = (seq + 1) & 0xffff; ts += 160; due += .02
            p = struct.pack('>BBHII', 0x80, 8, seq, ts, 0x99) + bytes([0xD5, 0x55] * 80)
            c.sendall(b'$\2' + struct.pack('>H', len(p)) + p); time.sleep(max(0, due - time.time()))
    except OSError:
        pass


def video(c, stop, NAL):
    seq, ts, i, fps = 1, 1000, 0, 15
    def rtp(pay, mark):
        nonlocal seq
        seq = (seq + 1) & 0xffff
        p = struct.pack('>BBHII', 0x80, (98 if HEVC else 96) | (0x80 if mark else 0), seq, ts & 0xffffffff, 0x1234) + pay
        c.sendall(b'$\0' + struct.pack('>H', len(p)) + p)
    due = time.time()
    try:
        while not stop.is_set():
            n = NAL[i % len(NAL)]; i += 1
            pic = is_picture(n)
            if len(n) < 1400:
                rtp(n, pic)
            else:
                h = 2 if HEVC else 1
                for o in range(h, len(n), 1390):
                    last = o + 1390 >= len(n)
                    f = (0x80 if o == h else 0) | (0x40 if last else 0) | KIND(n)
                    rtp((bytes([n[0] & 0x81 | 49 << 1, n[1], f]) if HEVC else bytes([n[0] & 0xe0 | 28, f])) + n[o:o + 1390], pic and last)
            if pic:
                ts += 90000 // fps; due += 1 / fps
                time.sleep(max(0, due - time.time()))
    except OSError:
        pass


class OneAtATime:
    """Python must not read and write one TLS connection from two threads at the same moment."""
    def __init__(self, c): self.c, self.lock = c, threading.Lock()
    def sendall(self, d):
        with self.lock: self.c.sendall(d)
    def recv(self, n):
        end = time.time() + 20
        while time.time() < end:
            if select.select([self.c], [], [], .05)[0] or (hasattr(self.c, 'pending') and self.c.pending()):
                with self.lock: return self.c.recv(n)
        return b''


def rtsp(raw):
    try:
        raw.settimeout(20)
        if not A.plain:
            if raw.recv(1, socket.MSG_PEEK) != b'\x16':       # like the real ones: plain connections are dropped
                raw.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack('hh', 1, 0)); raw.close(); return
            c = ctx.wrap_socket(raw, server_side=True)
        else:
            c = raw
        c = OneAtATime(c)
        nonce, buf, stop, loud = os.urandom(16).hex(), b'', threading.Event(), False
        while True:
            while b'\r\n\r\n' not in buf or buf[:1] == b'$':
                if buf[:1] == b'$' and len(buf) >= 4 and len(buf) >= 4 + struct.unpack('>H', buf[2:4])[0]:
                    buf = buf[4 + struct.unpack('>H', buf[2:4])[0]:]; continue
                d = c.recv(4096)
                if not d: stop.set(); return
                buf += d
            head, buf = buf.split(b'\r\n\r\n', 1); head = head.decode()
            m, uri = head.split(' ')[:2]; cs = re.search(r'CSeq: *(\d+)', head, re.I).group(1)
            auth = re.search(r'Authorization: (.*)', head)
            ok = auth and good(auth.group(1), m, {nonce})
            out = lambda code, extra='', body='': c.sendall(f'RTSP/1.0 {code}\r\nCSeq: {cs}\r\n{extra}{f"Content-Length: {len(body)}{chr(13)}{chr(10)}" if body else ""}\r\n{body}'.encode())
            if m != 'OPTIONS' and not ok:
                if auth: say('refused', where='video')
                out('401 Unauthorized', f'WWW-Authenticate: Digest realm="{REALM}", nonce="{nonce}"\r\n'); continue
            if '127.0.0.1' not in uri and A.host not in uri or not re.search(rf':{A.rtsp}/cam/(realmonitor|playback)\?channel=', uri):
                say('bad_uri', uri=uri); out('404 Not Found'); continue
            if m == 'OPTIONS': out('200 OK', 'Public: OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN, GET_PARAMETER\r\n')
            elif m == 'DESCRIBE':
                HEAD = HEADS[scene(uri)]
                e = lambda k: base64.b64encode(HEAD[k]).decode()
                v = f'm=video 0 RTP/AVP 98\r\na=control:trackID=0\r\na=rtpmap:98 H265/90000\r\na=fmtp:98 profile-id=1;sprop-sps={e(33)};sprop-pps={e(34)};sprop-vps={e(32)}\r\n' if HEVC else f'm=video 0 RTP/AVP 96\r\na=control:trackID=0\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1;profile-level-id={HEAD[7][1:4].hex()};sprop-parameter-sets={e(7)},{e(8)}\r\n'
                out('200 OK', f'Content-Base: {uri}/\r\nContent-Type: application/sdp\r\n', 'v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=Media Server\r\nt=0 0\r\na=control:*\r\n' + v + 'm=audio 0 RTP/AVP 8\r\na=control:trackID=1\r\na=rtpmap:8 PCMA/8000\r\nm=application 0 RTP/AVP 107\r\na=control:trackID=4\r\na=rtpmap:107 vnd.onvif.metadata/90000\r\n')
            elif m == 'SETUP':
                t = re.search(r'trackID=(\d)', uri).group(1)
                if t == '4': say('extra_track'); out('400 Bad Request'); continue
                loud = loud or t == '1'
                out('200 OK', f'Session: 77;timeout=60\r\nTransport: RTP/AVP/TCP;unicast;interleaved={"2-3" if t == "1" else "0-1"}\r\n')
            elif m == 'PLAY':
                out('200 OK', 'Session: 77\r\nRange: npt=0.000-\r\n'); say('play', uri=uri)
                threading.Thread(target=video, args=(c, stop, NALS[scene(uri)]), daemon=True).start()
                if loud: threading.Thread(target=sound_loop, args=(c, stop), daemon=True).start()
            elif m == 'TEARDOWN': stop.set(); out('200 OK'); return
            else: out('200 OK')
    except (OSError, ssl.SSLError):
        pass


def alone(s):
    """Windows would let two pretend cameras share one address, and nobody would notice. Refuse that."""
    if os.name == 'nt': s.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
    else: s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)


def serve_rtsp():
    s = socket.socket(); alone(s); s.bind((A.host, A.rtsp)); s.listen(20)
    while True:
        threading.Thread(target=rtsp, args=(s.accept()[0],), daemon=True).start()


threading.Thread(target=serve_rtsp, daemon=True).start()
class Server(ThreadingHTTPServer):
    allow_reuse_address = False
    request_queue_size = 64  # with the usual 5, Windows lets the sixth caller wait for two seconds
    def server_bind(self): alone(self.socket); super().server_bind()


srv = Server((A.host, A.http), H)
srv.daemon_threads = True
class Quiet(ThreadingHTTPServer): pass
srv.handle_error = lambda *_: None
srv.socket = ctx.wrap_socket(srv.socket, server_side=True, do_handshake_on_connect=False)
if A.open_settings:
    second = Server((A.host, A.open_settings), H); second.daemon_threads = True; second.handle_error = lambda *_: None
    threading.Thread(target=second.serve_forever, daemon=True).start()
say('ready')
srv.serve_forever()

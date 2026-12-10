"""Render a terminal lesson from lessons/<name>.yml.

usage: .venv/bin/python render.py <lesson-file> <en|ru> [--tape-only]

Narration: edge-tts, one mp3 per line, cached in cache/voice by text+voice hash.
Picture: VHS (terminal) in an isolated HOME. Scene starts follow the narration.
Output: out/<lesson id>-<lang>.mp4 (never overwrites published files).
"""
import hashlib, json, os, shutil, subprocess, sys, time
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent
CFG = json.loads((ROOT / 'config.json').read_text())
CACHE = ROOT / 'cache' / 'voice'
OUT = ROOT / 'out'
PAD_AFTER = 0.8
PAD_BEFORE = 0.4


def duration(path):
    r = subprocess.run(['ffprobe', '-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', str(path)],
                       capture_output=True, text=True, check=True)
    return float(r.stdout.strip())


def narrate(text, lang):
    voice = CFG['voices'][lang]
    key = hashlib.sha256(json.dumps({'t': text, 'v': voice}, sort_keys=True).encode()).hexdigest()[:24]
    mp3 = CACHE / f'{key}.mp3'
    if not mp3.exists():
        CACHE.mkdir(parents=True, exist_ok=True)
        part = mp3.with_suffix('.part')
        for attempt in range(10):
            r = subprocess.run([str(ROOT / '.venv' / 'bin' / 'edge-tts'), '-v', voice, '-t', text, '--write-media', str(part)],
                               capture_output=True, text=True)
            if r.returncode == 0 and part.exists() and part.stat().st_size > 2048:
                part.replace(mp3)
                time.sleep(3.0)
                break
            if attempt == 9:
                sys.exit(f'edge-tts failed: {r.stderr[-300:]}')
            time.sleep(min(15, 3 * (attempt + 1)))
    return mp3, duration(mp3)


def plan(lesson, lang):
    t, rows = 0.0, []
    typing = CFG['terminal']['typingMs'] / 1000
    for sc in lesson['scenes']:
        mp3, d = narrate(sc['say'][lang], lang)
        cmd = sc.get('run')
        typed = len(cmd) * typing if cmd else 0.0
        length = max(PAD_BEFORE + d + PAD_AFTER, PAD_BEFORE + typed + sc.get('wait', 0) + 1.0, sc.get('min', 0))
        rows.append({'start': t, 'audio': mp3, 'audio_start': t + PAD_BEFORE, 'cmd': cmd, 'typed': typed, 'length': length})
        t += length
    return rows, t


def tape(lesson, rows, home, out_mp4):
    c, v = CFG['terminal'], CFG['video']
    L = [f'Output "{out_mp4}"', 'Set Shell "bash"', f'Set FontSize {c["fontSize"]}',
         f'Set Width {v["width"]}', f'Set Height {v["height"]}', f'Set Theme "{c["theme"]}"',
         f'Set Margin {c["margin"]}', f'Set MarginFill "{c["marginFill"]}"', f'Set BorderRadius {c["borderRadius"]}',
         'Set WindowBar Colorful', 'Set Padding 24', f'Set TypingSpeed {c["typingMs"]}ms', 'Set Framerate ' + str(v['fps']),
         'Hide', f'Type "export HOME={home} PATH={home}/.local/bin:$PATH"', 'Enter',
         'Type "cd ~"', 'Enter']
    for e in lesson.get('env', []):
        L += [f'Type {json.dumps(e.replace("{ROOT}", str(ROOT)))}', 'Enter']
    L += ['Type "clear"', 'Enter', 'Sleep 300ms', 'Show']
    used = 0.0
    for r in rows:
        gap = r['start'] - used
        L.append(f'Sleep {int(round(gap * 1000))}ms')
        used = r['start']
        if r['cmd']:
            L += [f'Sleep {int(PAD_BEFORE * 1000)}ms', f'Type {json.dumps(r["cmd"])}', 'Enter']
            used += PAD_BEFORE + r['typed']
    L.append(f'Sleep {int(round((rows[-1]["start"] + rows[-1]["length"] - used) * 1000))}ms')
    for e in lesson.get('teardown', []):
        L += ['Hide', f'Type {json.dumps(e)}', 'Enter', 'Sleep 1500ms']
    return '\n'.join(L) + '\n'


def reset_stand(sql):
    c = os.environ.get('DOCS_MEDIA_DB_CONTAINER', 'tm1280-mysql-1')
    pw = os.environ.get('DOCS_MEDIA_DB_PASSWORD', 'tm1280pw')
    subprocess.run(['docker', 'exec', '-i', c, 'mysql', '-uforge', f'-p{pw}', 'forge'],
                   input=(ROOT / sql).read_text(), text=True, check=True, capture_output=True)


def render_web(lesson, lang, rows, total):
    OUT.mkdir(exist_ok=True)
    name = f'{lesson["id"]}-{lang}'
    work = OUT / f'{name}-web'
    state = os.environ.get('DOCS_MEDIA_STATE', str(OUT / 'state.json'))
    if lesson.get('reset'):
        reset_stand(lesson['reset'])
    scenes = []
    for sc, r in zip(lesson['scenes'], rows):
        scenes.append({'start': r['start'], 'length': r['length'], 'steps': sc.get('steps', [])})
    pj = OUT / f'{name}-plan.json'
    pj.write_text(json.dumps({'start': lesson['start'], 'clock': CFG['clock'], 'scenes': scenes}))
    subprocess.run(['node', str(ROOT / 'web' / 'record.mjs'), str(pj), state, str(work)], check=True)
    act = json.loads((work / 'actual.json').read_text())
    total = act['total']
    ins, flt, mix = [], [], []
    for i, (r, a) in enumerate(zip(rows, act['scenes'])):
        ins += ['-i', str(r['audio'])]
        ms = int((a['start'] + PAD_BEFORE) * 1000)
        flt.append(f'[{i + 1}:a]adelay={ms}|{ms}[a{i}]')
        mix.append(f'[a{i}]')
    flt.append(''.join(mix) + f'amix=inputs={len(rows)}:normalize=0,apad=whole_dur={total:.3f}[aud]')
    v = CFG['video']
    flt.append(f'[0:v]trim=start={act["trim"]:.3f},setpts=PTS-STARTPTS,scale=1760:990,pad={v["width"]}:{v["height"]}:80:45:color=0x6366F1,fps={v["fps"]}[base]')
    flt.append(f'color=c=0xF59E0B:s={v["width"]}x8:r={v["fps"]}:d={total:.3f}[bar]')
    flt.append(f'[base][bar]overlay=x=-W+W*t/{total:.3f}:y=H-8[v]')
    final = OUT / f'{name}.mp4'
    subprocess.run(['ffmpeg', '-v', 'error', '-y', '-i', act['video'], *ins, '-filter_complex', ';'.join(flt),
                    '-map', '[v]', '-map', '[aud]', '-t', f'{total:.3f}', '-c:v', 'libx264', '-pix_fmt', 'yuv420p',
                    '-crf', '20', '-c:a', 'aac', '-ar', '48000', '-movflags', '+faststart', str(final)], check=True)
    print(final, round(duration(final), 1), 's')


def main():
    lesson_file, lang = Path(sys.argv[1]), sys.argv[2]
    lesson = yaml.safe_load(lesson_file.read_text())
    rows, total = plan(lesson, lang)
    if lesson['kind'] == 'web':
        return render_web(lesson, lang, rows, total)
    OUT.mkdir(exist_ok=True)
    name = f'{lesson["id"]}-{lang}'
    silent = OUT / f'{name}-silent.mp4'
    home = Path(CFG['terminal']['homeLink'])
    if home.is_symlink():
        home.unlink()
    elif home.exists():
        shutil.rmtree(home)
    home.mkdir(parents=True)
    try:
        tmgr_bin = shutil.which('tmgr')
        if tmgr_bin:
            local_bin = home / '.local' / 'bin'
            local_bin.mkdir(parents=True, exist_ok=True)
            shutil.copy2(tmgr_bin, local_bin / 'tmgr')
        tp = OUT / f'{name}.tape'
        tp.write_text(tape(lesson, rows, str(home), silent))
        if '--tape-only' in sys.argv:
            print(tp)
            return
        env = {**{k: v for k, v in os.environ.items() if not k.startswith('TMGR_')}, 'TERM': 'xterm-256color'}
        subprocess.run(['vhs', str(tp)], check=True, env=env, cwd=ROOT)
    finally:
        if home.is_symlink():
            home.unlink()
        elif home.exists():
            shutil.rmtree(home, ignore_errors=True)
    ins, flt, mix = [], [], []
    for i, r in enumerate(rows):
        ins += ['-i', str(r['audio'])]
        ms = int(r['audio_start'] * 1000)
        flt.append(f'[{i + 1}:a]adelay={ms}|{ms}[a{i}]')
        mix.append(f'[a{i}]')
    flt.append(''.join(mix) + f'amix=inputs={len(rows)}:normalize=0,apad=whole_dur={total:.3f}[aud]')
    bar = f'color=c=0xF59E0B:s={CFG["video"]["width"]}x8:r={CFG["video"]["fps"]}:d={total:.3f}[bar]'
    flt.append(bar)
    flt.append(f'[0:v][bar]overlay=x=-W+W*t/{total:.3f}:y=H-8:shortest=0[v]')
    final = OUT / f'{name}.mp4'
    subprocess.run(['ffmpeg', '-v', 'error', '-y', '-i', str(silent), *ins, '-filter_complex', ';'.join(flt),
                    '-map', '[v]', '-map', '[aud]', '-t', f'{total:.3f}', '-c:v', 'libx264', '-pix_fmt', 'yuv420p',
                    '-crf', '20', '-c:a', 'aac', '-ar', '48000', '-movflags', '+faststart', str(final)], check=True)
    print(final, round(duration(final), 1), 's')


main()

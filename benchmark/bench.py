#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
"""Capture Pen Demo draws and panel submissions or analyze saved rounds offline."""
import argparse
import csv
from pathlib import Path
import re
import statistics
import subprocess
import sys
import uuid
import xml.etree.ElementTree as ET

ROWS = (650, 950, 1250, 1550, 1850)


def analyze(directory):
    rounds = sorted(directory.glob('*.draw'))
    if not rounds or {p.stem for p in rounds} != {p.stem for p in directory.glob('*.send')}:
        raise ValueError(f'{directory}: expected matching .draw and .send files')
    rows = []
    live = full = failed = total = 0
    for path in rounds:
        groups = []
        for t in map(float, path.read_text().splitlines()):
            if not groups or t - groups[-1][-1] > 500:
                groups.append([])
            groups[-1].append(t)
        if len(groups) != len(ROWS):
            raise ValueError(f'{path}: expected five strokes, found {len(groups)}')
        sends = []
        for line in path.with_suffix('.send').read_text().splitlines():
            ts, _, reason, _, mode, left, top, width, height, rc, _ = line.split()
            total += 1
            if int(rc):
                failed += 1
                continue
            live += reason == 'live'
            full += int(mode) != 0
            sends.append((float(ts) * 1000, int(left), int(top), int(width), int(height)))
        for y, draws in zip(ROWS, groups):
            start, end = draws[0], draws[-1]
            # Portrait (x, y) maps to panel (y, 1860 - x) at the stroke boundaries.
            hits = [(t, b, b+h) for t, a, b, w, h in sends
                    if start <= t < start + 1700 and a <= y < a+w]
            first = [t for t, lo, hi in hits if lo <= 1510 < hi]
            last = [t for t, lo, hi in hits if t >= end and lo <= 410 < hi]
            if not first or not last:
                raise ValueError(f'{path}: missing endpoint update at y={y}, {failed} failed sends')
            rows.append((path.stem, y, round(min(first)-start, 1), round(min(last)-end, 1),
                         sum(t <= end for t, _, _ in hits)))
    print(f'{directory}: {len(rows)} strokes, {total} submissions, {live} live '
          f'({live/len(rows):.2f}/stroke), {full} full, {failed} failed')
    for i, label in enumerate(('initial ms', 'completion ms', 'updates during drawing'), 2):
        values = [r[i] for r in rows]
        print(f'  {label}: median {statistics.median(values):g}, range {min(values):g}–{max(values):g}')
    return rows


def adb(*args):
    return subprocess.check_output(['adb', *args], text=True, timeout=60).strip()


def shell(command):
    return adb('shell', command)


def capture(directory, rounds):
    if rounds < 1:
        raise ValueError('rounds must be positive')
    if 'Physical size: 1860x2480' not in shell('wm size') or shell('getprop init.svc.go103-epd') != 'running':
        raise ValueError('expected a Go 10.3 running go103-epd')
    directory.mkdir(parents=True, exist_ok=False)
    unroot = shell('id -u') != '0'
    try:
        if unroot:
            adb('root')
            adb('wait-for-device')
        if shell('id -u') != '0':
            raise ValueError('this build must support adb root')
        info = shell('sha256sum /system/bin/epdbridge; cat /sys/class/power_supply/battery/temp')
        (directory/'device.txt').write_text(info+'\n')
        shell('input keyevent KEYCODE_WAKEUP; sleep 1; am start -W -n com.bookedos.pendemo/.MainActivity --es mode plain; sleep 1')
        ui = shell('''set -e
file=$(mktemp /data/local/tmp/pen-demo-XXXXXX)
trap 'rm -f "$file"' EXIT
uiautomator dump "$file" >/dev/null
cat "$file"''')
        tree = ET.fromstring(ui)
        buttons = {v.get('text'): v.get('bounds') for v in tree.iter('node')}
        if tree.get('rotation') != '0' or 'Drawing with: plain Android' not in buttons or 'Rectangle: off' not in buttons or 'Clear' not in buttons:
            raise ValueError('unlock the device and select plain Android, portrait, Rectangle off')
        x1, y1, x2, y2 = map(int, re.findall(r'\d+', buttons['Clear']))
        for i in range(1, rounds+1):
            print(f'Capturing round {i}/{rounds}', flush=True)
            marker = uuid.uuid4().hex
            # Keep cleanup on the tablet so an interrupted host can still release the override.
            data = shell(f'''set -e
f=/data/local/onyx/epd.override
logfile=/data/local/tmp/epd-sends.log
[ ! -e "$f" ] || {{ echo 'Existing epd.override, leaving it untouched' >&2; exit 1; }}
(set -C; echo send_trace=1 > "$f")
trap 'if [ "$(cat "$f")" = send_trace=1 ]; then rm "$f"; fi' EXIT
sleep 2
dumpsys window | grep mCurrentFocus | grep -q com.bookedos.pendemo
input tap {(x1+x2)//2} {(y1+y2)//2}
sleep 3
n=$(stat -c %s "$logfile")
log -t PENDEMO {marker}
for y in {' '.join(map(str, ROWS))}; do
    dumpsys window | grep mCurrentFocus | grep -q com.bookedos.pendemo
    input touchscreen swipe 350 $y 1450 $y 700
    sleep 1
done
sleep 1
tail -c +$((n+1)) "$logfile"
''')
            logs = shell('logcat -d -v raw -s PENDEMO:I')
            if marker not in logs:
                raise ValueError('Pen Demo log marker missing')
            draws = re.findall(r'^D (\S+) sample ', logs.split(marker)[-1], re.M)
            (directory/f'{i}.draw').write_text(''.join(t+'\n' for t in draws))
            (directory/f'{i}.send').write_text(''.join(line+'\n' for line in data.splitlines()
                                                        if re.match(r'^\d+\.\d+ ', line)))
    finally:
        if unroot:
            adb('unroot')
            adb('wait-for-device')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directories', nargs='+', type=Path)
    parser.add_argument('--capture', action='store_true', help='record into one new directory')
    parser.add_argument('--rounds', type=int, default=3)
    parser.add_argument('--csv', type=Path)
    args = parser.parse_args()
    if args.capture:
        if len(args.directories) != 1:
            parser.error('capture takes one output directory')
        capture(args.directories[0], args.rounds)
    rows = [(d.name, *row) for d in args.directories for row in analyze(d)]
    if args.csv:
        with args.csv.open('w', newline='') as out:
            writer = csv.writer(out, lineterminator='\n')
            writer.writerow(('build','run','y','first_draw_to_start_send_ms','last_draw_to_end_send_ms','sends_during_drawing'))
            writer.writerows(rows)


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, subprocess.SubprocessError, ET.ParseError) as error:
        sys.exit(str(error))

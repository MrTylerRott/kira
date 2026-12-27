"""Логотип «Киры»: буква «К» из звуковых полосок на ярком фоне.
python icon.py ПАПКА_ЗНАЧКОВ ПАПКА_ОКНА (нужны pillow и google-chrome: рисует SVG)."""
import base64, io, subprocess, sys, tempfile
from PIL import Image

def bar(x, top, end, w):
    return f'<rect x="{x - w / 2}" y="{top}" width="{w}" height="{end - top}" rx="{w / 2}"/>'

# Полоски стоят тесно, чтобы и в 32 точках читалась буква. Совсем мелкому значку — сплошная «К».
BARS = bar(290, 214, 810, 118) + bar(446, 420, 604, 104) + bar(584, 316, 484, 104) + bar(584, 540, 708, 104) + bar(722, 214, 386, 104) + bar(722, 638, 810, 104)
PLAIN = '<g fill="none" stroke="#fff" stroke-width="150" stroke-linecap="round" stroke-linejoin="round"><path d="M322 236V788"/><path d="M716 236L470 512L716 788"/></g>'

def svg(n, plate=1.0, plain=False):
    """plate — какую часть холста занимает подложка: у Mac вокруг значка положен отступ."""
    s, o = plate, 512 * (1 - plate)
    mark = PLAIN if plain else f'<g fill="#fff">{BARS}</g>'
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="{n}" height="{n}" viewBox="0 0 1024 1024"><defs>
<linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ff7d55"/><stop offset=".48" stop-color="#e0389f"/><stop offset="1" stop-color="#5a2cff"/></linearGradient>
<radialGradient id="hi" cx=".22" cy=".06" r=".95"><stop offset="0" stop-color="#fff" stop-opacity=".30"/><stop offset=".6" stop-color="#fff" stop-opacity="0"/></radialGradient></defs>
<g transform="translate({o} {o}) scale({s})"><rect width="1024" height="1024" rx="230" fill="url(#bg)"/><rect width="1024" height="1024" rx="230" fill="url(#hi)"/>{mark}</g></svg>'''

def draw(n, plate=1.0, plain=False):
    big = n * max(1, -(-256 // n))  # мелкое рисуем крупнее и уменьшаем: края ровнее
    with tempfile.TemporaryDirectory() as d:
        page = f'<style>body{{margin:0;background:transparent}}img{{display:block}}</style><img src="data:image/svg+xml;base64,{base64.b64encode(svg(big, plate, plain or n <= 24).encode()).decode()}">'
        open(f'{d}/i.html', 'w').write(page)
        subprocess.run(['google-chrome', '--headless', '--no-sandbox', '--disable-gpu', '--hide-scrollbars', '--default-background-color=00000000', f'--user-data-dir={d}/p', f'--screenshot={d}/i.png', f'--window-size={max(big, 500)},{big + 200}', f'file://{d}/i.html'], check=True, stderr=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
        im = Image.open(io.BytesIO(open(f'{d}/i.png', 'rb').read())).convert('RGBA').crop((0, 0, big, big))
    return im.resize((n, n), Image.LANCZOS) if big != n else im

if __name__ == '__main__':
    out, ui = sys.argv[1:3]
    open(f'{out}/icon.svg', 'w').write(svg(1024))
    draw(1024, .805).save(f'{out}/icon.icns')
    for n in (32, 128):
        draw(n).save(f'{out}/{n}x{n}.png')
    sizes = (16, 20, 24, 32, 40, 48, 64, 128, 256)
    each = [draw(n) for n in sizes]
    each[-1].save(f'{out}/icon.ico', sizes=[(s, s) for s in sizes], append_images=each[:-1], bitmap_format='bmp')
    draw(128).save(f'{ui}/logo.png')
    open(f'{out}/tray.rgba', 'wb').write(draw(32, plain=True).tobytes())  # у часов значок сжимается до 16 точек: там нужна сплошная буква
    # Картинки установщика Windows: слева на первом и последнем экране и в шапке остальных.
    a, b = (38, 16, 66), (112, 32, 132)
    side = Image.new('RGB', (164, 314))
    side.putdata([tuple(round(p + (q - p) * min(1, y / 314 * .8 + x / 164 * .35)) for p, q in zip(a, b)) for y in range(314) for x in range(164)])
    m = draw(104)
    side.paste(m, (30, 92), m)
    side.save(f'{out}/setup-side.bmp')
    head = Image.new('RGB', (150, 57), (255, 255, 255))
    m = draw(44)
    head.paste(m, (98, 6), m)
    head.save(f'{out}/setup-head.bmp')

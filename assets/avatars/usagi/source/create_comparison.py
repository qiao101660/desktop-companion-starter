"""Create a local visual review sheet. User reference is not a model texture."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'validation' / 'comparison'
OUT.mkdir(exist_ok=True)
font_path = r'C:\Windows\Fonts\msyh.ttc'
font = ImageFont.truetype(font_path, 23)
small = ImageFont.truetype(font_path, 16)
title = ImageFont.truetype(font_path, 30)
canvas = Image.new('RGB', (1320, 780), '#F6F3ED')
draw = ImageDraw.Draw(canvas)
draw.text((34, 23), '乌萨奇 · 用户参考造型校准 v2', font=title, fill='#29251E')
draw.text((34, 72), '先对比实际造型，再检查加载与动画；自动测试不代表相似度认证。', font=small, fill='#716B5F')
panels = [
    ('用户提供的 2D 参考', ROOT / 'reference' / 'user-reference.png', True),
    ('校准前 · 旧版 3D', OUT / 'before-front.png', False),
    ('校准后 · 当前 3D', ROOT / 'validation' / 'renders' / 'front.png', False),
]
for index, (label, path, reference) in enumerate(panels):
    x = 22 + index * 436
    draw.rounded_rectangle((x, 115, x + 404, 715), radius=18, fill='white')
    draw.text((x + 20, 133), label, font=font, fill='#29251E')
    image = Image.open(path).convert('RGBA')
    if reference:
        image = image.crop((75, 35, 307, 360))
    else:
        image = image.crop(image.getchannel('A').getbbox())
    scale = min(374 / image.width, 518 / image.height)
    image = image.resize((round(image.width * scale), round(image.height * scale)), Image.Resampling.LANCZOS)
    canvas.paste(image, (x + (404 - image.width) // 2, 184 + (518 - image.height) // 2), image)
draw.text((34, 740), '个人非商业同人原型 · 非官方素材 · 侧背形体由建模推断 · 参考图仅供本地比对', font=small, fill='#716B5F')
canvas.save(OUT / 'visual-comparison.png')
print(OUT / 'visual-comparison.png')

"""Build the three native edit descriptions from a shared frame schedule."""

import json
import shutil

from signals import CAPTION_IN, CAPTION_OUT, CLIP, FPS, H, LOGO, TITLE, W


def ffmpeg(assets):
    cmd = ["ffmpeg", "-nostdin", "-loglevel", "error"]
    for name in ["shot0.mp4", "shot1.mp4", "shot2.mp4", "logo.png",
                 "line0.png", "line1.png", "line2.png", "mix.wav"]:
        cmd.extend(["-i", assets / name])
    filters = ("[0:v][1:v][2:v]concat=n=3:v=1:a=0[cut];"
               f"[cut][3:v]overlay={LOGO[0]}:{LOGO[1]}[v0]")
    for i in range(3):
        start, end = i * CLIP + CAPTION_IN, i * CLIP + CAPTION_OUT
        filters += (f";[v{i}][{i+4}:v]overlay={TITLE[0]}:{TITLE[1]}:"
                    f"enable='between(n,{start},{end-1})'[v{i+1}]")
    return cmd + ["-filter_complex", filters, "-map", "[v3]", "-map", "7:a",
                  "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18", "-c:a", "aac"]


def hyperframes(root, assets):
    project = root / "hf" / "project"
    shutil.copytree(assets, project / "assets")
    items = []
    for i in range(3):
        items.append(f'<video muted playsinline id="v{i}" src="assets/shot{i}.mp4" '
                     f'class="clip" data-start="{i*CLIP/FPS}" data-duration="{CLIP/FPS}" '
                     'data-track-index="0"></video>')
        items.append(f'<img id="c{i}" src="assets/line{i}.png" class="clip caption" '
                     f'data-start="{(i*CLIP+CAPTION_IN)/FPS}" '
                     f'data-duration="{(CAPTION_OUT-CAPTION_IN)/FPS}" data-track-index="1">')
    (project / "index.html").write_text(f"""<!doctype html>
<html><head><meta charset="utf-8"><style>
body {{margin:0;background:black;overflow:hidden}}
#main, video {{width:{W}px;height:{H}px}}
video, img {{position:absolute;top:0;left:0}}
.caption {{left:{TITLE[0]}px;top:{TITLE[1]}px;z-index:1}}
#logo {{left:{LOGO[0]}px;top:{LOGO[1]}px;z-index:2}}
</style></head><body>
<div id="main" data-no-timeline data-composition-id="main" data-start="0" data-duration="6"
 data-width="{W}" data-height="{H}">
{chr(10).join(items)}
<img id="logo" class="clip" src="assets/logo.png" data-start="0" data-duration="6" data-track-index="2">
<audio id="mix" src="assets/mix.wav" data-start="0" data-duration="6" data-track-index="3"></audio>
</div></body></html>
""", encoding="utf-8")
    return ["node", "node_modules/hyperframes/bin/hyperframes.mjs", "render", "project",
            "--workers", "1", "--fps", str(FPS), "--crf", "18", "--frames-cache-dir", "off",
            "--output"]


def remotion(root, assets, browser):
    project = root / "rmtn"
    shutil.copytree(assets, project / "public")
    constants = json.dumps(dict(W=W, H=H, fps=FPS, clip=CLIP, logo=LOGO, title=TITLE,
                                start=CAPTION_IN, duration=CAPTION_OUT-CAPTION_IN))
    (project / "index.jsx").write_text('''import React from "react";
import {registerRoot, Composition, Sequence, OffthreadVideo, Html5Audio, Img, staticFile} from "remotion";
const {W, H, fps, clip, logo, title, start, duration} = ''' + constants + ''';
const place = ([left, top]) => ({position:"absolute",left,top});
const Film = () => <>
  {[0,1,2].map((i) => <Sequence key={i} from={i*clip} durationInFrames={clip}>
    <OffthreadVideo muted src={staticFile("shot"+i+".mp4")}/>
    <Sequence from={start} durationInFrames={duration}>
      <Img src={staticFile("line"+i+".png")} style={place(title)}/>
    </Sequence>
  </Sequence>)}
  <Img src={staticFile("logo.png")} style={place(logo)}/>
  <Html5Audio src={staticFile("mix.wav")}/>
</>;
registerRoot(() => <Composition id="Film" component={Film} width={W} height={H}
  fps={fps} durationInFrames={3*clip}/>);
''', encoding="utf-8")
    return ["node", "node_modules/@remotion/cli/remotion-cli.js", "render", "index.jsx",
            "Film", "--browser-executable", browser, "--codec=h264", "--crf=18",
            "--concurrency=1", "--audio-codec=aac"]

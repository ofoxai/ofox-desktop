# Blender camera preview

Open **Local rough cut → Blender camera preview** on a saved storyboard.
Checking for Blender is opt-in. If detection fails, open the
[official installer page](https://www.blender.org/download/), install Blender
4.5 or later using the operating system, then check again. The app never
installs or updates an executable on its own. Skip returns keyboard focus to
the panel button. A failed download, insufficient resources or a cancelled
render leaves the existing footage, review and export controls available.

Choose a shot, a bottle, box or can, and an orbit, dolly or crane move.
Render and scrub the local MP4 before applying it. A geometric stand-in tests
timing and framing. It cannot verify the real product, its hidden surfaces,
printing or materials. The blank face marker is intentional. Applying a
preview replaces just that shot's source using the current timeline version
and preserves the existing trims and previous exports. Reordering a timeline
also reorders the shot menu. Local previews never start a paid generation.

## Use a preview to guide one shot

Open **Models & budget** after keyframe review and choose **Use Blender
motion** for the next shot. Select a preview and check playback, the complete
set of approved images, the original image-based estimate, amounts already
spent, the remaining budget and the selected region. The video route has an
unknown price. The original estimate is useful for comparison only. The
spending limit cannot guarantee a maximum charge on this request.

The gateway receives the reviewed image or images for that shot and one
local MP4 as inline references. The images guide the product's appearance
and no longer fix exact first and last frames. The OBJ, other takes and other
shots stay local. Confirm that the supplied images cover the visible product
angles for an orbit, crane or turntable move. With insufficient evidence,
keep the preview local. A front-only restriction disables video guidance.
The workflow currently excludes narrated productions and retakes.

The host requires the same saved revision, owner, authority generation,
region, message, shot, duration, model, published preview ID and SHA-256
digest. It checks both the quoted and current model's video-reference mode.
Older previews without a digest remain usable for local edits. Render a new
one for guidance. The private MP4 limit is 25 MiB.

For Seedance 2.x the host checks the selected MP4 in a private temporary
directory after verifying its digest. A 3∶4 preview below 409,600 pixels
per frame is scaled to 576 × 768. A 9∶16 preview below that floor is
scaled to 486 × 864. This preserves the framing and timing of older previews.
The original file stays intact. The scaled reference is silent and the
requested output resolution stays unchanged. A failed conversion blocks
submission. This adjustment applies only to approved Blender guidance.
It does not transcode arbitrary chat attachments.

Only the explicit unknown-price approval allows one submission. Changing
the take cancels consent. After one successful shot the next shot waits for
another decision. A rejection with a confirmed zero charge allows a separate
approval of the reviewed image route. If delivery or billing is uncertain,
the project stays paused. The app never makes a public copy of the input,
submits a second request automatically or infers a charge from a missing
receipt.

An HTTP 400 without a charge receipt keeps the shot paused. The same
rule applies after restarting. A conflicting cost or task identifier on
an authentication error also blocks automatic resubmission.

### Verification and live comparison

The local test gateway covers both configured regions, including reference
encoding, authorization, refusal, dropped connections and the single-shot
pause. The browser check used a local five-second MP4, two preview choices
and keyboard navigation at 900 × 600 in three languages and both themes.
Run `pnpm exec vitest run tests/components/VideoGuide.test.tsx`. After
`pnpm assistant:prepare`, run
`cargo test --manifest-path src-tauri/Cargo.toml --test assistant_host -- video_guide --include-ignored`
with FFmpeg and ffprobe on the path to check the submitted MP4 as well.

For the offline comparison a separate Blender 4.5.18 LTS camera preset
targeted a 12% push over five seconds. The 324 × 576 input used 36 camera
poses, 120 encoded frames, two CPU threads, 36.89 seconds of rendering and
about 504 MiB peak resident memory. A proxy based on the width of a gold
cap at eleven evenly spaced samples measured +10.9% for the preview input
and +56.1% and +56.8% for two existing directly generated shots. Gloss and
lighting affect the measurement. The application's standard push uses a
different camera path.

On 2026-12-16 one authorized live request to the ofox.ai region used Seedance
2.0 Mini, 480p, 9∶16, five seconds and no audio. It sent the original
perfume image and the 38,017-byte H.264 preview as inline references, with
the motion instruction used by the host. The gateway returned HTTP 400.
A read-only lookup matched one failed task by submission time, model and
prompt digest. The provider identified the video reference at `content[2]`
and required at least 407,696 pixels per frame. The input had 186,624.
Both standard preview sizes (324 × 432 and 540 × 720) also fall short.
The task had no itemized charge. Its $0.106 estimate cannot establish
whether it was billed. No public upload or automatic retry followed.

With FFmpeg 9.0.2 on macOS, scaling the original input to 486 × 864 took
0.61 seconds and about 125 MiB peak resident memory. The output has 120
frames at 24 fps and 419,904 pixels per frame. On both simulated regions
the host tests decoded the actual request payload for this input size,
the two built-in sizes and a 576 × 768 control. All four cases preserved
the saved preview. The already large control also kept its original bytes
in the request. The same tests verified that a missing charge on HTTP 400
blocks fallback, while a confirmed zero still allows a new decision.

On 2026-12-16 a separately approved API test in the ofox.ai region sent
the same product image and prompt as the failed request. Only the inline
motion reference changed, to the 486 × 864 MP4. A single submission
returned a silent 496 × 864 video with 121 frames at 24 fps. It decoded
fully. The comparison copy uses the first 120 frames of each clip. The
figures below use the complete originals, including the final frame.

| Shot | Cap width change | Absolute error from 12% (pp) | Motion RMSE (pp) | Elapsed (s) | Reported USD |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Direct 1](assistant-video-trial.md) | +56.1% | 44.1 | 31.68 | 176.73 | 0.0886165 |
| Direct 2 | +56.8% | 44.8 | 30.44 | 149.28 | 0.0886165 |
| Guided | +24.8% | 12.8 | 9.16 | 204.61 | 0.1059009 |

At each of eleven evenly spaced frames, express cap width as a percentage
change from that clip's first frame. Motion RMSE is the root mean square
difference from the resized reference's curve in percentage points. The
reference itself measured +10.1% by this proxy. Elapsed time is from POST
to observed completion, excluding local preparation and download. The two
direct shots were reused. Neither their charges nor the unknown cost of
the initial rejection are included in the successful request's cost.

In the sampled frames the guided take retained the gold cap, fluted blue
bottle, loop emblem and visible base. Its highlight crossed the label.
It opened wider than the direct shots and still overshot the target.
The direct controls used a first frame. Guidance uses an image reference
and a motion instruction in addition to the reference video. This small
comparison cannot isolate the effect of Blender or predict typical results.
The live trial used an isolated API harness. The installed desktop flow
and live delivery in the other region remain unverified.

For a matched comparison retain the same product image, prompt, model,
duration, resolution and region. Record the input and output trajectories,
deviation from the intended move, silhouette, label and material fidelity,
local rendering time, peak memory, transfer size, job latency and actual
provider receipt for each route. Inspect each output separately.

## Working with a real model

1. Under the shape selector choose **3D model**. Select **Import OBJ** and
   pick a local mesh. Choose a previously imported model to render a new take
   without reopening the original file.
2. Check the count of vertices and faces and the original XYZ dimensions.
   Choose Y or Z as the up axis. The studio uses a uniform scale.
3. Choose studio, warm key or cool rim lighting and steel, glazed ceramic or
   matte clay. Choose an orbit, dolly or crane move and a stationary product,
   slowing turn or gravity bounce. The bounce accelerates at 9.81 studio units
   per second squared with 0.48 restitution at the level floor. A shot over two
   seconds plays this trajectory in slow motion. These parameters illustrate
   movement and do not establish a real product's physical properties.
4. Render and step through the 540 × 720 MP4. Check the silhouette, proportions
   and motion against the original. The preview shows the settings used for
   the selected take, even if the controls have since changed. Confirm the
   check and choose **Use for this shot**. Export the rough cut normally.

The native picker accepts a UTF-8 Wavefront OBJ up to 8 MiB, with at most
60,000 vertices and 100,000 triangle or quad faces. Use three-coordinate
vertices and positive or relative position indices. Triangulate larger
polygons before exporting. The importer ignores texture coordinates, normals,
object and material names, comments and material-library declarations. It
never follows their paths. It rejects nonfinite coordinates, invalid indices,
degenerate faces, custom executable directives and Blender project files.
Only referenced vertices and indexed faces are stored in a private numeric
mesh, along with the displayed name, counts, dimensions and SHA-256 digest.
The host checks that geometry again when staging a render, including restored
backups. Third-party assets and skills cannot supply Python code. The script
uses Blender's [mesh API](https://docs.blender.org/api/4.5/bpy.types.Mesh.html)
and refuses geometry that Blender would have to repair.

## Execution boundary

- The host checks the current owner, generation, region, live message, shot ID
  and duration. The only scene options admitted by IPC are typed presets.
  Neither executable paths nor scripts come from IPC, chat or model files.
- On macOS use the Blender Foundation signed application in Applications or
  the user's Applications directory. The host verifies the developer team and
  bundle identifier. A macOS sandbox denies network access and restricts file
  writes to a private temporary directory and the null device. Windows uses
  the standard Blender Foundation directory in Program Files. Linux checks
  `/usr/bin/blender`. There is no signature check on Windows or Linux.
- Launch with factory settings, automatic scripts disabled, offline mode,
  empty environment except necessary OS variables and private resource paths.
  The host ships the only Python entry point. A dedicated process group or
  Windows Job isolates cancellation. The network and write restrictions of
  the macOS sandbox are specific to that OS.
- Cycles uses CPU, two render threads, four samples and 324 × 432 proxy or
  540 × 720 product PNGs. A
  one-to-sixty-second shot uses twelve poses per second up to 36 poses. Longer
  shots hold each pose for more frames. Require 128 MiB of temporary free
  space. The proxy deadline is three minutes and the model deadline is six minutes. FFmpeg encodes a silent
  H.264/AAC MP4 at 24 fps and decodes every frame before publication.
- The result is a private project attachment. It is excluded from ordinary
  chat input. The media protocol verifies the completed message, region,
  shot and duration on every read. A failed or cancelled render never
  overwrites the previous cut. Ordinary imported MP4 files remain private.

## Verification

`pnpm exec vitest run tests/components/VideoPrevis.test.tsx tests/components/VideoCut.test.tsx`
covers opt-in detection, skipping, official-link failure, device limits,
localized controls, reordered shots, model import, manual review and explicit timeline edits. The browser
check used a stubbed host and real MP4 playback in the assistant at
900 × 600 in English, Chinese and Japanese, light and dark. Keyboard checks
included opening the panel, rendering, play/pause, stepping one frame,
applying the clip and returning focus on skip.

After `pnpm assistant:prepare`, run
`cargo test --manifest-path src-tauri/Cargo.toml --lib video_cut_blender -- --include-ignored`
on a host with FFmpeg, ffprobe and Blender. On macOS the test build also
accepts an absolute `OFOX_TEST_BLENDER` executable in a verified read-only
disk image. This override is absent from the production build.

Verified locally on macOS arm64 with signed Blender 4.5.18 LTS from the
official read-only disk image and FFmpeg 9.0.2. A 24-pose orbit took 19.36 s
in Cycles and encoded to 48 decoded video frames and silent AAC in two
seconds of playback. The host regression exercised the scoped media protocol,
version preservation, motion checksums and rejection of untrusted scene
arguments. No paid model was called. Installer failures are simulated, and
the installed desktop app and native Windows execution remain unverified.

A second macOS run imported an original ribbed flask OBJ with 3,844 vertices,
4,064 faces and dimensions 65.6 × 65.6 × 168.5 in source units. A warm-key
steel orbit with a gravity bounce took 90.48 seconds on CPU. FFmpeg decoded
all 48 H.264 frames and the 2-second silent AAC track. A twelve-image contact
sheet showed the cap, shoulders, ribs and base throughout the descent,
rebound and settling phase. The browser replay exercised keyboard selection,
the confirmation switch and applying just the chosen shot. The fixture was
created for this test. It does not validate the geometry or surface finish of
a customer's product.

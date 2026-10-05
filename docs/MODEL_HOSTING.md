# Hosting the model files

By default the app downloads each model from the place its authors publish it: Hugging Face, the
sherpa-onnx releases on GitHub, and `meetily.towardsgeneralintelligence.com` (the Parakeet v3 files, the
default speech model). The last one is a server we do not control. For design partners, and for anyone who
installs the app, setup should not depend on those staying up, so a release can fetch from storage we run.

## How it works
Build with `SKJALD_MODELS_URL=https://models.example.com` (as with `SKJALD_CLOUD_URL`). The app then asks
`https://models.example.com/<upstream host>/<upstream path>` for every model. `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin`
becomes `https://models.example.com/huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin`.
The app's size checks do not change. Unset, nothing changes: it downloads from upstream.
There is **no fallback**: with a mirror set, a missing file fails the download, so verify before shipping.

## Steps
1. Fill a folder: `scripts/mirror-models.sh model-mirror` (resumable). `scripts/mirror-models.sh --list` shows what it will fetch.
   All 26 files are well over 15 GB (Whisper's large models, four write-up models). For design partners mirror what the app
   recommends: `MIRROR_ONLY='parakeet-tdt-0.6b-v3|Qwen3.5-2B|gemma-3-1b|titanet|pyannote|ggml-(base|small|large-v3-turbo)\.bin' scripts/mirror-models.sh model-mirror`.
   A model that is not on the mirror fails to download in a build that uses it, so keep the list in step with what the app offers.
2. Put that folder where a public `https` address can reach it, keeping the layout. Any static file host works:
   - **Object storage** (S3-compatible: Cloudflare R2, Backblaze B2, Hetzner Object Storage, or Maskin's if it has one):
     `rclone sync model-mirror remote:bucket`, public read. Keeps downloads off the API server.
   - **A static container on the Coolify host**, next to `skjald-api`, with its own domain and its own volume. Not inside
     the API container: the starting host in `cloud/docs/DEPLOY.md` has 2 vCPU, 2 GB RAM and 20 GB of disk, and downloads
     of 1 to 3 GB per new install would compete with audio uploads.
3. Check it: `scripts/mirror-models.sh --verify https://models.example.com` (every file present, same size as upstream).
4. Build the app with `SKJALD_MODELS_URL` set.

## Not covered here
- **hviske** (Danish) is not in the mirror. Its weights are CC BY-NC and may only go to design partners, so they must not be
  on a public address.
- The mirror is not signed. A file whose size is wrong is rejected by the app; one with the right size but other contents is not.

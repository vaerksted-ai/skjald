# Model downloads: what was checked, and what a person with a phone must check

`skjald-ios/Sources/Features/ModelDownload/BackgroundModelDownloader.swift` downloads every model through a **background
`URLSession`**, keeps resume data when a transfer is stopped, and starts over by itself when the server will not continue.

## 1. The real hosts (probed 2026-10-12, read-only)

Method: for every address `cargo run -p skjald-core --example model-urls` prints (26 files), a `HEAD` chain and a one-byte
`GET` with `Range: bytes=0-0`, following redirects. No model was downloaded.

| Host | Files | Redirect | `Accept-Ranges: bytes` | Range answer | Validators on the final response |
|---|---|---|---|---|---|
| `huggingface.co` (Whisper, 4 write-up models, Parakeet v2) | 20 | 302 to `us.aws.cdn.hf.co/xet-bridge-us/...` | yes (one tiny file, `vocab.txt`, omits the header but still answers 206) | `206`, correct `Content-Range: bytes 0-0/<size>` | strong `ETag` (the file's sha256); **no `Last-Modified`** |
| `meetily.towardsgeneralintelligence.com` (Parakeet v3, default speech model) | 4 | none | yes | `206`, correct `Content-Range` | `ETag` (S3-style, `"...-78"` for multipart) **and** `Last-Modified` |
| `github.com` releases (diarization: titanet, pyannote) | 2 | 302 to `release-assets.githubusercontent.com` | yes | `206`, correct `Content-Range` | `ETag` **and** `Last-Modified` |

Every one of the 26 answered `206` with a `Content-Range` whose total equals the size in the app's catalogue where the catalogue
states one (Parakeet v3 and v2, exact bytes). Details that matter:

- **Hugging Face redirects to a signed CDN address that lives 3600 s** (`Expires=` in the URL). iOS stores that final address in the
  resume data, so a transfer resumed *more than an hour later* is sent to an expired address and refused (403). GitHub's signed
  address (`se=`) is much shorter-lived. This is the case the downloader now handles by starting over (see 2).
- The Hugging Face CDN object is **addressed by its content hash** (the hash is in the path), so a resumed transfer cannot be spliced
  onto changed bytes there. `/resolve/main/...` itself is mutable (it points at the newest commit), which a *fresh* start picks up.
- **Both the Hugging Face CDN and the Parakeet v3 host ignore a non-matching `If-Range`**: asked `Range` + `If-Range: "wrong"` they
  still answer `206` instead of `200` (checked with a one-byte range). RFC 9110 says they should send the whole file. For the
  content-addressed CDN that is harmless; for the Parakeet v3 host (a plain object store, mutable path, server we do not control) a
  file replaced in the middle of a paused download would be **joined to the old bytes**. The core's size check (`exact_bytes`) catches
  a change of size, not same-size different contents. Nothing in the app checks a hash; `docs/MODEL_HOSTING.md` says the same of the
  mirror. A checksum for the Parakeet v3 files would close it; not done here (product change).
- `416` for a range past the end, as it should.
- `hviske` (Danish) was not probed (gated, not downloaded by the app).

`SKJALD_MODELS_URL` (the mirror, `docs/MODEL_HOSTING.md`) rewrites every address to `<mirror>/<upstream host>/<path>`; a mirror must
therefore answer `Range`/`206` with `Content-Range` and a stable `ETag` too. Test it the same way before shipping:
`curl -sIL -r 0-0 -D - -o /dev/null <mirror url>`.

## 2. The downloader against a server that behaves like those hosts (ran)

`scripts/test-model-download.sh` (needs `python3` and the Swift toolchain; ~3 minutes) starts
`Tests/BackgroundModelDownload/rangeserver.py`, which does `Range` (206, `Content-Range`), `If-Range`, `ETag`, `Last-Modified`,
`Accept-Ranges`, a throttle, and the ways a host can misbehave, then runs `BackgroundModelDownloader` (a real background
`URLSession`) against it, one process per mode, checking bytes with SHA-256 against the server's own:

| Mode | What it proves |
|---|---|
| `ok`, `404`, `cancel` | whole file and progress; a 404 errors and leaves no file; a stop is reported as `CANCELLED` |
| `nospace` | disk-full guard: twice the model's size must be free, else `NO_SPACE:` and nothing starts |
| `wifi` | Wi-Fi-only rule: waits on cellular, starts on the "Download now" tap, a small file passes the cap with the switch off, starts by itself when Wi-Fi returns |
| `resume` | resume data the server cannot use falls back to a fresh start |
| `range_resume` | stop at 8 MB, the transfer is listed as paused with the bytes kept, the next `download` sends `Range: bytes=N-` **with `If-Range`**, gets `206`, and the file is whole with the right SHA-256; exactly two requests |
| `range_changed` | the file changed while paused (new `ETag`, same size): the resume gets `200`, the final file is the **new** version whole, not old bytes joined to new |
| `range_ignored` | a server that ignores `Range` (always `200`): the file still ends whole and right |
| `range_403`, `range_416` | the server refuses the resumed request (expired signed address; unsatisfiable range): the downloader starts over and finishes. **This failed before the fix**: the refusal arrives as a finished "file" with status 403/416, not as an error, so the transfer failed with "The server answered 403" and the person had to retry |
| `drop` | the connection is cut at 8 MB: the system resumes it itself (the log shows `Range: bytes=8388608-`, `206`) and the file is whole and right |
| `xproc_a`, `xproc_b` | stop in one process, exit; a **new** process lists the paused transfer and resumes it asking only for the rest. **This failed before the fix**: the resume file was named after `String.hashValue`, which Swift seeds per process, so after an app kill the data was never found and the file restarted from zero |

Fixed in `BackgroundModelDownloader.swift`: (1) a stable name for the resume file (FNV-1a of the key), (2) a refused resumed request
(non-2xx on a resumed task) restarts from the beginning once, like every other refused resume.

Observed on macOS, relevant to what the log shows: when a server answers a resume with a full `200` (changed file or no Range
support), macOS's `URLSession` accepts the body as the file; the downloader's restart branch covers the OS versions that refuse it
(`NSURLErrorCannotResume`). Which one iOS 16.4 to 26 does was **not** observed.

## 3. NOT proven (needs a physical device or the real hosts)

- A background `URLSession` surviving **the app being killed** on iOS (swipe up in the app switcher, or jetsam): the system should
  finish the file and relaunch the app (`handleEvents`, `urlSessionDidFinishEvents`). The Mac harness runs the delegate in a normal
  process; it cannot prove iOS's daemon (`nsurlsessiond`) behaviour, relaunch, or the destination move from `UserDefaults`.
- `cancel(byProducingResumeData:)` and iOS's own resume against **Hugging Face's real CDN** (strong `ETag`, no `Last-Modified`,
  signed redirect target) and the Parakeet v3 host. The local server mimics their headers; Apple's resume-data rules (it needs an
  `ETag` or `Last-Modified` and `Accept-Ranges`) are satisfied on paper, not observed.
- The one-hour signed-address expiry on the real CDN (resume after > 1 h): the local `range_403` stands in for it.
- `isExpensive` as the cellular signal (Personal Hotspot, Low Data Mode), the 200 MB cellular cap on a real network, the "Download
  now" tap, and the transition Wi-Fi to cellular mid-transfer.
- Low Power Mode, Background App Refresh off, a locked phone for many minutes, and a real full disk (the harness fakes `freeSpace`).
- That the core accepts the file the downloader leaves (`SkjaldCore` validation and activation after `download` returns).

## 4. Manual test on a device (about 30 minutes plus waiting)

Use a build installed on a real iPhone with at least 8 GB free, on Wi-Fi. Pick **Qwen3.5-2B** (1.28 GB) or Whisper **small**
(488 MB) from the Models page; the first is easier to interrupt. Keep a Mac with Console.app (device logs, filter `nsurlsessiond`
and `skjald`) nearby if you can; otherwise the Models page progress is the evidence.

1. **Plain run.** Download Whisper small on Wi-Fi to the end. *Expect* progress to 488 MB, then "Ready"; transcription works.
2. **Stop and continue.** Start Qwen3.5-2B, wait for ~30%, tap Stop. *Expect* the row to say Paused with the size received (not
   0). Tap Resume. *Expect* progress to continue from about the same percentage, not from 0, and the file to finish. (A fresh start
   from 0 means resume data was not kept: write down the percentage before and after.)
3. **Locked phone.** Start Qwen3.5-2B, lock the phone, leave it 5 minutes. *Expect* it finished or further along when unlocked.
4. **App switched away, then killed.** Start Qwen3.5-2B at ~20%. Press Home. Swipe the app away in the app switcher (this is a
   force-quit: iOS then cancels background transfers for the app **unless** the system already owns them; note what happens, it is the
   real answer). Wait 2 minutes, open the app. *Expect* either the transfer finished by the system and the model is there, or it is
   listed as Paused with the bytes kept and Resume continues from there. **A model that vanished with no row, or a restart from
   0 with no explanation, is a bug.** A kill by the system (not by hand) behaves differently: use Xcode > Debug > Stop (does not kill
   the system's transfer) as a second variant.
5. **Airplane mode.** Mid-transfer, switch Airplane mode on for 60 seconds, then off. *Expect* it to continue by itself
   (`waitsForConnectivity`), no error row.
6. **Wi-Fi only (default on).** Turn Wi-Fi off, leave cellular on, start a download. *Expect* "Waiting for Wi-Fi" and **zero** bytes
   moving (check Settings > Cellular > Skjald). Tap "Download now": *expect* it starts on cellular. Turn Wi-Fi on mid-wait with a
   second queued model: *expect* it starts by itself.
7. **Wi-Fi only off, the cap.** Switch "Download on Wi-Fi only" off. On cellular a 59 MB model (Whisper base q5_1) starts at once;
   Qwen3.5-2B (over 200 MB) still waits for the tap.
8. **Lost Wi-Fi mid-transfer.** On Wi-Fi start Qwen3.5-2B, walk out of range / switch Wi-Fi off at ~30% with the switch off, cellular on.
   *Expect* "Waiting for Wi-Fi" for an over-cap model, resuming when Wi-Fi returns.
9. **Disk full.** Fill the phone until less than 2x the model is free (Settings > General > iPhone Storage shows free space; copy
   videos to it, or pick the biggest model, Qwen3.5-4B 2.7 GB, on a phone with < 5.5 GB free). *Expect* the row to say it needs
   twice the size free with a link to Storage, no download starting.
10. **Resume after more than an hour.** Start Qwen3.5-2B, stop at ~20%, leave the phone 70 minutes, Resume. *Expect* a restart from 0
    that finishes by itself (the signed address expired, section 1), with no error row. If the row shows "The server answered
    403", the fix in this PR is not in the build.
11. **Mirror, if one is configured** (`SKJALD_MODELS_URL`): repeat 2 and 4 against it.

Record for each: build number, iOS version, device, what you saw, and Console excerpts for 2, 4 and 10.

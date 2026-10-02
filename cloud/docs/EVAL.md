# Validating Skjald Cloud on real meetings

The ADR's win condition for Skjald Cloud: **10 real 30 to 60 minute meetings, cost per audio hour logged,
accuracy close to local Whisper, no dropped or repeated words at chunk joins.** `scripts/eval/` is the harness
that produces that evidence. No real recordings exist yet; everything in "Synthetic validation" below is plumbing
validation on text-to-speech, not a result.

## What to record

Ten recordings of 30 to 60 minutes, real meetings with the people's consent, covering:

| Setting | Files | Why |
|---|---|---|
| Quiet 1:1 (laptop or phone mic) | 2 | The easy case; any failure here is a bug, not the audio |
| Noisy room (cafe, open office, fan) | 2 | Whisper's hallucination and drop-out regime |
| Several speakers on one phone mic, on a table | 3 | Overlap, distance, the case the iPhone app will actually see |
| Danish (any of the above) | at least 3, overlapping the rows | Danish is the commercial focus and the weakest Whisper language |

Include at least one with a lot of continuous talk and few pauses (a presenter, a fast talker): see "Dropped words" below.

Put them in one directory, any ffmpeg-readable format (m4a, mp3, wav, mp4, ...). **Take the comparison transcripts
from the same audio** (below). A human-corrected reference for 2 or 3 of them (a 10 minute excerpt is enough) turns "close to local Whisper"
into a measured number; without one the harness can only report disagreement.

## Run it

```bash
node cloud/scripts/dev-db.mjs &                          # or any Postgres
set -a; . cloud/.env; set +a
CHUNK_SECONDS=300 pnpm --dir cloud exec tsx src/index.ts &   # the service, at the chunk size you want to test

pnpm --dir cloud exec tsx scripts/eval/run.ts ~/recordings --out ~/recordings/eval \
  --consistency 180          # also run each file at 180 s chunks on a second service (see below)
```

Per file it uploads, polls, fetches the result, reads cost/model/language from the `jobs` row (`DATABASE_URL`,
or `--log <file>` with the service's stdout containing `job_done` lines), then deletes the job (`--keep` to keep).
Output in `--out`: `eval-<date>.md` (the report), `eval-<date>.json`, and per file `<name>.cloud.txt|json`.
The exit code is 1 if any job failed. Cost: about $0.012 per audio hour for transcription plus a few cents per job
for the outcome model, and `--consistency` doubles it.

| Option / env | |
|---|---|
| `EVAL_API_KEY` | Bearer key; default the first key in `API_KEYS` |
| `EVAL_SERVICE_URL` / `--url` | the service, default `http://localhost:8787` |
| `EVAL_CHUNK_SECONDS` / `--chunk`, `--overlap` | the chunk size and overlap **the service runs at**. The service's own env is `CHUNK_SECONDS`, `CHUNK_OVERLAP_SECONDS`; the harness only needs them to reproduce the join plan, so set both to the same value. With a per-language route that has its own `chunkSeconds`, pass that one |
| `--consistency <s>` | second run at this chunk size, see below |
| `--url-b <url>` | with `--consistency`: use this running service for the second run instead of spawning one |
| `--language` | sent as the job's language (default `auto`, like the app) |
| `--min-gap <s>` | shortest transcript-less stretch that counts as a gap (default 10) |
| `--local-json <path>` | the app's `transcripts.json` (single audio file) or a directory of `<name>.json`; `<name>.local.json` next to the audio works too |
| `--synthetic` | label the report as synthetic audio |

Next to `<name>.m4a`: `<name>.txt` (plain text), `<name>.srt` or `<name>.vtt` is the human reference.
Helpers: `scripts/eval/make-synthetic.mjs <dir> [minutes]` builds the synthetic set; `scripts/eval/eval-db.mjs`
starts a throwaway Postgres on `EVAL_DB_PORT` (default 54351) for when the shared one is busy.

`--consistency` spawns a second instance of the service (tsx `src/index.ts`) at the other chunk size **with its own
database** (`<db>_evalb`, created and dropped through your `DATABASE_URL`), because two workers on one jobs table would claim each
other's jobs. It needs `DATABASE_URL`, `OPENROUTER_API_KEY` and `API_KEYS` in the environment.

## What it measures

- **Speed, cost.** Wall clock from upload to done; RTF = wall / audio seconds; `cost_usd` (transcription plus outcome) and $ per audio hour. Cost needs `DATABASE_URL` or `--log`.
- **WER and CER** (`--ref` files, or local transcript). Word error rate by Levenshtein over normalised words: lower case, Unicode letters and digits only, apostrophes dropped, hyphens and other punctuation are word breaks. **Not handled:** digits vs spelled numbers ("12" vs "tolv"), "10 %" vs "ti procent", compounds split differently (Danish "sommerferie" / "sommer ferie"), fillers ("øh"), spelling variants, speaker labels. These all count as errors, so on real speech WER reads a few points pessimistic; compare cloud and local through the same normaliser, never against numbers from elsewhere.
- **Join quality, no reference needed.** The harness re-plans the chunks with the service's own `planChunks` and `detectSilences` over the same file, giving the join positions, then reports:
  - **Repeats**: a run of 3 or more words (at least two distinct) that appears twice, with at most 8 words between the copies, straddling a join. That is what an unmerged overlap looks like. A speaker genuinely repeating a phrase back to back is flagged too; the report quotes the text so you can judge.
  - **Gaps**: stretches longer than `--min-gap` with no transcript line that nonetheless carry audible energy (outside ffmpeg `silencedetect` -35 dB / 0.35 s), with the distance to the nearest join. Music, room tone or a far-away speaker also show up here; "at a join" (within 5 s) is the number that matters for the criterion.
  - Limits: only meaningful when the model returns timestamps; line timings inside a line are interpolated; a word dropped inside a line that still exists is invisible to both checks.
- **Self-consistency.** The same audio at two chunk sizes (`--consistency`): the WER of the two transcripts against each other. Model non-determinism puts a floor under it, so it is an **upper bound** on join damage, and a large number says "look at where they differ", not "the joins are broken" (see the synthetic result below, where the difference came from the model, not from the joins).

## Comparing with local Whisper (copy-paste)

For each recording, process the **same audio file** in the Skjald app (Import, or a recording you kept the audio for) with local
Whisper. The app writes `transcripts.json` into the meeting folder (`audio/common.rs write_transcripts_json`):

```json
{"version": "1.0", "last_updated": "...", "total_segments": 120,
 "segments": [{"id": "...", "text": "...", "timestamp": "...", "audio_start_time": 0.0, "audio_end_time": 4.2, "duration": 4.2, "sequence_id": 0}]}
```

```bash
# the meeting folder is under the app's recordings directory, named after the meeting
cp "<meeting folder>/transcripts.json" ~/recordings/standup-2026-10-03.local.json     # same base name as the audio file
pnpm --dir cloud exec tsx scripts/eval/run.ts ~/recordings --out ~/recordings/eval     # column "WER vs local" fills in
# one file only, from anywhere:  --local-json "<meeting folder>/transcripts.json"
```

Add a human-corrected `standup-2026-10-03.txt` for at least 3 files. The report then also shows local Whisper's own WER against the
same reference, and the accuracy criterion compares the two (cloud may be at most 5 points worse).

## What counts as a pass

The report ends with PASS / FAIL / INCONCLUSIVE per criterion (`judge()` in `scripts/eval/lib.ts`, thresholds in `DEFAULT_CRITERIA`).
**Thresholds are proposals, not ADR numbers; the owner should confirm them.**

| Criterion | PASS | FAIL | Otherwise |
|---|---|---|---|
| 10 real 30 to 60 minute meetings | at least 10 files of 30 to 60 min and no failed job | any job failed | INCONCLUSIVE (the harness cannot tell real from synthetic: `--synthetic` is only a label) |
| Cost per audio hour logged | every job has a cost; read the overall $/h against the plan price | | INCONCLUSIVE when cost is missing. No ceiling is set in the ADR |
| Accuracy close to local Whisper | with references: cloud WER at most 5 points above local's on every file, at least 10 files | worse than that on any file | without a human reference only disagreement is known (limit 15 %); never FAIL, since it does not say which side is wrong |
| No dropped or repeated words at joins | 0 repeats, 0 audible gaps at a join, worst self-consistency WER at most 5 %, on 10 in-range files each with a consistency run | any repeat, any gap at a join, or consistency above 5 % | INCONCLUSIVE with fewer files or no consistency run |

Before calling it a pass, also read the per-file Detail section and open a handful of the quoted joins in `<name>.cloud.txt`
against the audio; the automated counts are a screen, not a proof.

## Synthetic validation (not a real meeting)

**Synthetic speech is far easier than real meetings**: one clean TTS voice, no noise, no overlapping speakers, no
hesitations, perfectly regular pace, scripted sentences built from a small vocabulary. These numbers show the harness works end to end and
what the service does in the best case; they say nothing about accuracy on real meetings, and
the "10 real meetings" criterion stays INCONCLUSIVE. Run 2026-10-01 with `make-synthetic.mjs` (macOS `say`, voices Sara
and Samantha), the real service and real OpenRouter (`openai/whisper-large-v3-turbo`, default outcome model), the service at
`CHUNK_SECONDS=120` (not the production 300, so a 10 minute file has 5 to 6 joins), `--consistency 75`, `--min-gap 5`:

| File | Duration | Wall | RTF | Cost | $/audio h | WER vs script | Join repeats | Gaps >5 s (at join) | Self-consistency WER (120 s vs 75 s) | Chunks |
|---|---|---|---|---|---|---|---|---|---|---|
| Danish, pauses between sentences | 11:32 | 1:05 | 0.094 | $0.0197 | $0.102 | 4.5% | 0 | 0 (0) | 2.11% | 7 |
| English, pauses between sentences | 8:48 | 1:13 | 0.138 | $0.0118 | $0.080 | 1.6% | 1 | 0 (0) | 0.33% | 6 |
| Danish, **no pauses** (worst case: no silence for a cut to land in) | 10:00 | 1:08 | 0.113 | $0.0140 | $0.084 | 11.6% | 0 | 4 (2) | 13.12% | 6 |

(`WER vs local` for the English file, 1.9%, used a stand-in "local transcript" made from the script with one typo, only to exercise `--local-json`; it is not local Whisper.)

What the run showed:

- **Cost** is $0.08 to $0.13 per audio hour for transcription plus outcome, and mostly the outcome model: transcription alone is about $0.012 per hour. The same job varied (the Danish pauses file was $0.0254 in an earlier identical run, the outcome length changes) so quote a range, not a figure.
- **Speed**: RTF 0.09 to 0.14, i.e. a 10 minute file in about a minute with 3 chunks in flight; a 60 minute meeting at 300 s chunks is expected to take roughly 6 to 8 minutes. Not measured at that length.
- **Model non-determinism is real**: the Danish pauses file scored 6.4% WER in one run and 4.5% in the next, with the same service and chunking. Treat single-digit WER differences between runs as noise, and self-consistency below about 2 to 3% as the floor.
- **Dropped words without pauses (finding)**: with continuous speech, 4 of ~20 thirty-second windows ended 7 to 9 s early (e.g. a line covering 0:30 to 0:53, the next starting at 1:00), losing about 18 words each: 118 deleted words of 1517. The gaps sit on the model's 30 s window boundaries (0:53, 3:23, 3:51, 9:52), not on our chunk joins, so this is the speech model's own behaviour on speech with nothing to resync on, but our 2 s overlap does not recover it. Real meetings have pauses, but a fast presenter might not. To check on real recordings; the harness reports it as "gaps" (use `--min-gap 5`, the default 10 s would have missed all four).
- **A real join artefact was caught** in the English pauses file: the line `According to the latest circumstances,` (193.0 s) followed by the full `According to the latest surveys the development ...` (194.4 s). The join at 3:14 sits in a pause, but the 2 s overlap lets the first chunk hear the start of the next sentence, mis-hears it, and `stitch` keeps that line because it starts before the next chunk's offset. A first run of the harness (before the repeat rule required the copies to be within 8 words of each other) also flagged phrase repeats that were not artefacts: the scripted sentences reuse openers. Possible fixes (not made, `src/` belongs to others): no overlap when the cut is in a silence; or drop a trailing fragment that the next chunk's first line starts with (an edit-distance prefix match).
- **Self-consistency** was 0.3% and 2.1% where there were pauses and 13.1% without; the latter is the dropped-window effect above landing at different places, which is why the number is read as an upper bound.
- Language detection: the service stored no language (`?` in the table) because no route exists for any language, so it never detects (`jobs.language` is null by design, README "Models by language").

Reproduce: `node cloud/scripts/eval/make-synthetic.mjs /tmp/syn 10`, start the service with `CHUNK_SECONDS=120`, then
`EVAL_CHUNK_SECONDS=120 pnpm --dir cloud exec tsx scripts/eval/run.ts /tmp/syn --out /tmp/syn-eval --consistency 75 --synthetic --min-gap 5`.
Total OpenRouter spend for the whole session (two full runs and aborted attempts): roughly $0.2.

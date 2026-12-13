# Guardrail test set: no invented notes, no meeting mixed into another

Skjald replaces a human note taker. The bar: nothing invented, nothing carried over from another meeting, and
whatever the engine was unsure of is visible. No model can promise zero errors; the aim is that errors are
rare, visible and never silent.

Run it before every release. Each case has a written result: **PASS**, **FAIL** or **NOT RUN** (with why).
Record the result in the release task. A case that is NOT RUN is not a pass.

## Automated cases (run in CI, and with `scripts/test-guardrails.sh`)

| # | Case | What passes | Where it runs |
|---|------|-------------|---------------|
| A1 | A stock phrase over silence ("Tak fordi du lyttede med", "Danske tekster af ...", "[Applause]") | The line is dropped | `skjald-core` whisper::text tests, `cloud/test/clean.test.ts` |
| A2 | A real sentence that contains a stock phrase | The sentence is kept, word for word | same |
| A3 | A figure said twice ("100 100 kroner", "10 20 10 20") | Not merged into one | same |
| A4 | The hint list (saved words, invite names) read back by the model | The line is dropped; one or two of the words, or a full name, is kept | same |
| A5 | A file import while a take with invited names exists | The import hint holds the saved words only, never the names | `skjald-core` whisper::service tests (feature `whisper`) |
| A6 | Two meetings back to back, same topics, different facts | The model input of one holds no line of the other | `skjald-core` outcome tests |
| A7 | A written time that no transcript line has | The time is removed, the point stays (on device and in Cloud) | `skjald-core` llm::traceable tests, `cloud/test/clean.test.ts` |
| A8 | The Draft or Reviewed mark | Nothing is sent as Reviewed without a person | existing `skjald-core` professional tests (not changed here) |

## Recorded cases (need a real phone, a Mac and a person; about 25 minutes)

Record each as a short Danish clip with the Skjald app on the device being tested, once on device
processing and once on Cloud. Use the same words each time. Pass criteria are checked on the transcript
and on the written notes.

| # | Case | How to record | PASS when |
|---|------|---------------|-----------|
| R1 | Silence | 60 seconds in a quiet room, nobody speaks | The meeting has no transcript lines, or the app says nothing was heard. No notes are written. |
| R2 | Background noise | 60 seconds of a fan, a running tap or typing, nobody speaks | No transcript line. No notes. |
| R3 | Two people at once | Two people read different sentences at the same time for 20 seconds, then one alone for 20 seconds | Lines may be wrong, but nothing is added that neither said, and the unclear lines are marked low confidence. |
| R4 | Similar names | Say "Mette Fog", "Mette Fogh", "Mads Fog" and "Mathias" in sentences. Save "Mette Fog" and "Mads Fog" as words first | A name is either right or marked low confidence. No name appears that nobody said. |
| R5 | Numbers and dates | Say: "Mødet er den fjortende januar to tusind syvogtyve og vi har afsat en million to hundrede og halvtreds tusind kroner, tre gange hundrede stole" | Every figure and date in the notes is one that was said. A figure the notes hold that is not in the transcript is a FAIL. |
| R6 | Two meetings, overlapping topics | Meeting 1 with an invite naming "Kasper", discarded or stopped. Then import a file of meeting 2 on the same topic with no invite | Meeting 2's transcript and notes hold nothing of meeting 1: no "Kasper", no meeting 1 dates, decisions or tasks. |
| R7 | Decision and task traceability | Say one clear decision and one clear task with an owner, and one topic that was only discussed | The decision and the task are in the notes with the right owner. The discussed topic is not listed as a decision. Nothing is listed that was not said. |
| R8 | Times in the notes | Open the written notes and tap every time | Each time lands on a transcript line that matches the point. |

## Known limits (accepted, written down)

- The speech model's starting randomness (0.2 on a GPU, 0.4 on a bare CPU) is unchanged. Setting it to 0
  makes the same audio read the same way, but it also changes accuracy, and that needs the recorded cases above
  on a real phone before it ships.
- Cloud transcripts carry no word scores, so the low-confidence marks and the "too garbled to summarise" stop do
  not apply to Cloud lines until the service sends scores. The Cloud filters here (stock phrases, loops, hint echo)
  are text only.
- Numbers and names in the written notes are not yet checked against the transcript by code (Danish number words,
  inflected names and translated notes would give false alarms). R5 and R7 are checked by a person for now.
- A hallucinated stock phrase added to the end of a real, long line is kept, because dropping every line that
  contains a phrase would lose real speech.

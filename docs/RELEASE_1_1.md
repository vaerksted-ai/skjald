# Skjald iPhone and iPad 1.1: release text

Drafts for the 1.1 release. Nothing here is live. Publish only when App Store Connect reads Ready for Distribution
(release routine, steps 7 and 8). Every line below is a merged change on main at 62f2a7a, and plans stay off in this build.
The Danish and Swedish lines need a native read before they go into App Store Connect.

## What's New (App Store, English US)

- Recording with a locked screen is more dependable. While you record on the phone the screen stays awake, so live speech does not stop, and a write-up that is waiting for Skjald to come to the front carries on when you return.
- Smaller phones start with a lighter speech model, so a take does not run out of memory.
- Your saved words and the names from the calendar event help spell the write-up on the phone. When you have not chosen a number of speakers, the invitees cap how many voices are kept.
- If a take stops being recorded (full storage, silent microphone) or a send fails, Skjald says so in plain words.
- Recording and write-ups on the phone are free, with no meeting limit.

## What's New (Danish)

- Optagelse med låst skærm er mere driftsikker. Mens du optager på telefonen, forbliver skærmen tændt, så den levende tekst ikke stopper, og en opsummering, der venter på, at Skjald kommer frem, fortsætter, når du vender tilbage.
- Mindre telefoner starter med en lettere talemodel, så en optagelse ikke løber tør for hukommelse.
- Dine gemte ord og navnene fra kalenderbegivenheden hjælper med stavningen i opsummeringen på telefonen. Hvis du ikke har valgt et antal talere, sætter de inviterede en øvre grænse for, hvor mange stemmer der beholdes.
- Hvis en optagelse holder op med at blive optaget (ingen plads tilbage, stum mikrofon), eller en afsendelse fejler, siger Skjald det i almindelige ord.
- Optagelse og opsummering på telefonen er gratis, uden grænse for antal møder.

## What's New (Swedish)

- Inspelning med låst skärm är pålitligare. Medan du spelar in på telefonen förblir skärmen tänd så att livetexten inte stannar, och en sammanfattning som väntar på att Skjald ska komma i förgrunden fortsätter när du kommer tillbaka.
- Mindre telefoner startar med en lättare talmodell så att en inspelning inte får slut på minne.
- Dina sparade ord och namnen från kalenderhändelsen hjälper till med stavningen i sammanfattningen på telefonen. Om du inte har valt antal talare sätter de inbjudna en gräns för hur många röster som behålls.
- Om en inspelning slutar spelas in (fullt lagringsutrymme, tyst mikrofon) eller ett utskick misslyckas säger Skjald det med enkla ord.
- Inspelning och sammanfattning på telefonen är gratis, utan gräns för antal möten.

## Changelog entry (CHANGELOG.md and site/changelog.html, newest first)

Heading: 1.1, <date App Store Connect reads Ready for Distribution>

The second App Store release of Skjald for iPhone and iPad.

### New

- **Recording with a locked screen is more dependable.** The screen stays awake while you record on the phone, so live speech does not stop. A write-up that is waiting for Skjald to come to the front carries on when you return, and keeps the sections it has finished.
- **A take survives the app being closed.** Each finished live line is saved as you go, so a take that is killed before Stop keeps its words.
- **Choose the room microphone.** The recording screen lists the microphones available, shows a level meter before and during the take, and runs without the phone-call sound processing.
- **Better spelling.** Saved words and the names from the calendar event help spell the write-up on the phone. The transcript shows how many words you corrected.
- **Fewer wrong speakers.** When a meeting is linked to a calendar event and you have not chosen a number of speakers, the invitees cap how many voices are kept.

### Fixed

- **Smaller phones no longer run out of memory by default.** A phone with under about 5 GB of memory starts with the small speech model. The large model stays under Models with a memory warning.
- **Failures say what happened.** A full disk, a failed write, a silent microphone and a failed send now show a plain line. The technical text is in Settings, Diagnostics.
- Text in the app about privacy and Cloud now matches what the app does.

### Good to know

- Recording and write-ups on the phone are free, with no meeting limit.
- Skjald Cloud plans are not on sale in this version.
- Syncing meetings between devices is not available.

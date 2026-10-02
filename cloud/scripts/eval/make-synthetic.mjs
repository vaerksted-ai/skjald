// Builds synthetic test audio with macOS `say` + ffmpeg, and the matching reference .txt:
//   node scripts/eval/make-synthetic.mjs <out-dir> [minutes=10]
// Writes syn-da-pauses, syn-en-pauses, syn-da-nopauses (.m4a + .txt). Synthetic speech is far easier than
// a real meeting: one clean voice, no noise, no overlap, no hesitation. It checks the plumbing, not accuracy.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";

const out = path.resolve(process.argv[2] ?? "syn");
const minutes = Number(process.argv[3] ?? 10);
mkdirSync(out, { recursive: true });

let seed = 7;
const rnd = () => ((seed = (seed * 1664525 + 1013904223) % 4294967296) / 4294967296);
const deck = (xs) => {
  let bag = [];
  return () => (bag.length || (bag = [...xs].sort(() => rnd() - 0.5)), bag.pop());
};

const LANGS = {
  da: {
    voice: "Sara",
    open: ["På mandagens møde", "I forrige uge", "Ifølge Mette", "Efter gennemgangen af budgettet", "Da vi talte med kunden", "I løbet af efteråret", "Under punktet om planlægning", "Set fra Jonas' side", "Hvis vi ser på tallene", "Sidste kvartal", "På den korte bane", "Ifølge de seneste målinger"],
    subj: ["teamet", "leverandøren", "projektlederen", "marketingafdelingen", "den nye kollega", "bestyrelsen", "kunderådgiveren", "udviklingsgruppen", "økonomichefen", "driftsafdelingen", "vores partner i Aarhus", "styregruppen"],
    verb: ["besluttede at udskyde", "foreslog at gennemgå", "bad om en forklaring på", "var enige om at prioritere", "ville gerne sikre sig", "glædede sig over", "udtrykte bekymring for", "arbejdede videre med", "skrev et notat om", "bad om flere tal for", "ville sammenligne", "regnede med at afslutte"],
    obj: ["lanceringen af den nye hjemmeside", "aftalen om vedligeholdelse", "testen på de tre pilotkontorer", "planen for oplæringen", "prisen på licenserne", "rapporten om kundetilfredshed", "flytningen til det nye lokale", "budgettet for næste år", "tidsplanen for ombygningen", "den gamle lagerløsning", "kontrakten med transportfirmaet", "udkastet til strategien"],
    why: ["fordi svarene fra kunderne kom senere end ventet", "så ingen skulle stå med ansvaret alene", "selvom tallene ikke helt passede", "da der manglede en ordentlig risikovurdering", "indtil juridisk afdeling havde kigget på det", "for at spare mindst fjorten procent", "fordi vejret havde forsinket leverancerne", "men uden at tabe overblikket", "så det kunne nå frem før sommerferien", "og alle skulle have besked senest fredag", "efter en lang og ret konstruktiv diskussion", "for at kunne holde fast i den oprindelige plan"],
  },
  en: {
    voice: "Samantha",
    open: ["At Monday's meeting", "Last week", "According to Anna", "After reviewing the budget", "When we spoke to the customer", "Throughout the autumn", "Under the item on planning", "From Peter's point of view", "If we look at the numbers", "Last quarter", "In the short term", "According to the latest surveys"],
    subj: ["the team", "the supplier", "the project lead", "the marketing department", "the new colleague", "the board", "the account manager", "the development group", "the finance director", "the operations team", "our partner in Leeds", "the steering committee"],
    verb: ["decided to postpone", "suggested going through", "asked for an explanation of", "agreed to prioritise", "wanted to make sure of", "was pleased about", "voiced concern about", "kept working on", "wrote a memo about", "asked for more figures on", "wanted to compare", "expected to finish"],
    obj: ["the launch of the new website", "the maintenance agreement", "the trial at the three pilot offices", "the plan for onboarding", "the price of the licences", "the report on customer satisfaction", "the move to the new premises", "next year's budget", "the schedule for the renovation", "the old warehouse system", "the contract with the haulage firm", "the draft of the strategy"],
    why: ["because the customers' answers arrived later than expected", "so nobody would be left holding the responsibility alone", "even though the figures did not quite add up", "since a proper risk assessment was missing", "until legal had taken a look at it", "in order to save at least fourteen percent", "because the weather had delayed the deliveries", "without losing the overview", "so it could be ready before the summer holidays", "and everyone had to be told by Friday at the latest", "after a long and fairly constructive discussion", "in order to stay with the original plan"],
  },
};

function build(lang, words) {
  const L = LANGS[lang];
  const picks = Object.fromEntries(["open", "subj", "verb", "obj", "why"].map((k) => [k, deck(L[k])]));
  const sentences = [];
  let n = 0;
  while (n < words) {
    const s = `${picks.open()} ${picks.subj()} ${picks.verb()} ${picks.obj()}, ${picks.why()}.`;
    sentences.push(s);
    n += s.split(/\s+/).length;
  }
  const paragraphs = [];
  for (let i = 0; i < sentences.length; i += 6) paragraphs.push(sentences.slice(i, i + 6));
  return paragraphs;
}

const words = Math.round(minutes * 150); // ~170 wpm at say's default, minus pauses
for (const [name, lang, pauses] of [["syn-da-pauses", "da", true], ["syn-en-pauses", "en", true], ["syn-da-nopauses", "da", false]]) {
  const paras = build(lang, words);
  const ref = paras.map((p) => p.join(" ")).join("\n\n");
  const script = pauses ? paras.map((p) => p.join(" [[slnc 700]] ")).join(" [[slnc 1400]] ") : paras.map((p) => p.join(" ")).join(" ");
  const base = path.join(out, name);
  writeFileSync(`${base}.txt`, ref + "\n");
  writeFileSync(`${base}.say.txt`, script);
  execFileSync("say", ["-v", LANGS[lang].voice, "-f", `${base}.say.txt`, "-o", `${base}.aiff`]);
  // The no-pause variant is the worst case for joins: strip any gap longer than 0.2 s that `say` adds at full stops.
  const af = pauses ? [] : ["-af", "silenceremove=stop_periods=-1:stop_duration=0.15:stop_threshold=-45dB"];
  execFileSync("ffmpeg", ["-y", "-v", "error", "-i", `${base}.aiff`, ...af, "-c:a", "aac", "-b:a", "64k", `${base}.m4a`]);
  execFileSync("rm", [`${base}.aiff`, `${base}.say.txt`]);
  console.log(name, "written");
}

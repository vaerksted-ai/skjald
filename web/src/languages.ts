/** Meeting language (what is spoken) and summary language (what the write-up is in). Names are English: the service passes them to the writer as they are. */
export const MEETING_LANGUAGES: Array<{ code: string; label: string }> = [
  { code: "auto", label: "Detect automatically" },
  { code: "da", label: "Dansk" },
  { code: "en", label: "English" },
  { code: "sv", label: "Svenska" },
  { code: "no", label: "Norsk" },
  { code: "de", label: "Deutsch" },
];

export const SUMMARY_LANGUAGES: Array<{ value: string; label: string }> = [
  { value: "", label: "Same as the meeting" },
  { value: "Danish", label: "Dansk" },
  { value: "English", label: "English" },
  { value: "Swedish", label: "Svenska" },
  { value: "Norwegian", label: "Norsk" },
  { value: "German", label: "Deutsch" },
];

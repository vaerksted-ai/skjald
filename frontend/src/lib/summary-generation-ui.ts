// The top-bar generate control (a dropdown, which turns into a Stop button while working) shows
// until a summary exists. It must also show whenever a generation is running: regenerating over
// existing text otherwise leaves nothing on screen that can stop it.
export function showGenerateControl(hasSummary: boolean, isGenerating: boolean): boolean {
  return !hasSummary || isGenerating;
}

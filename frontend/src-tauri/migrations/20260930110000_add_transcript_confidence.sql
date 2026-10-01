-- How sure the transcription engine was of each line, kept per row.
--
-- confidence       0..1, the engine's own probability for the least certain word on the
--                  line (Whisper token probabilities, Parakeet softmax). NULL when the engine gave
--                  none: rows from before this column, imported text, and any engine
--                  that does not expose probabilities. Never a guess.
-- uncertain_word   the word the engine was least sure of, as it wrote it. Only kept on
--                  a low-confidence line (see LOW_CONFIDENCE_BELOW), where it is the
--                  word that made the line low.
-- uncertain_start / uncertain_end
--                  where that word stands in `transcript` (Unicode scalar offsets,
--                  end exclusive). The original text only: a correction is an
--                  overlay (transcript_edits) and never rewrites this row.
ALTER TABLE transcripts ADD COLUMN confidence REAL;
ALTER TABLE transcripts ADD COLUMN uncertain_word TEXT;
ALTER TABLE transcripts ADD COLUMN uncertain_start INTEGER;
ALTER TABLE transcripts ADD COLUMN uncertain_end INTEGER;

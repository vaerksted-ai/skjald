-- Settings for the experimental voice-driven "Agent Command" HUD button
-- prototype: whether it's enabled and which local Ollama vision model to use.
-- Single-row table (id = '1'), kept separate from `settings` to mirror
-- `local_api_settings`'s pattern for a distinct, independently-toggled feature.
CREATE TABLE IF NOT EXISTS agent_command_settings (
    id TEXT PRIMARY KEY DEFAULT '1',
    enabled INTEGER NOT NULL DEFAULT 0,
    vision_model TEXT
);

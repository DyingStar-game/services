-- What no NPC may say, kept by the admins (words and phrases, normalised: lower case,
-- no accents). The gateway refuses an act that says one of them.
CREATE TABLE speech_blocklist (
    id        BIGSERIAL PRIMARY KEY,
    phrase    TEXT NOT NULL UNIQUE,
    added_by  TEXT,
    added_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

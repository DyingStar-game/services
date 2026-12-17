-- Rates an admin sets per client token; NULL = the service's own (the gateway's defaults).
ALTER TABLE gateway_tokens
    ADD COLUMN writes_per_hour INTEGER CHECK (writes_per_hour BETWEEN 0 AND 100000),
    ADD COLUMN say_per_minute  INTEGER CHECK (say_per_minute BETWEEN 1 AND 600);

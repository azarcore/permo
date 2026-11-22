-- Row-level append-only triggers do not fire on TRUNCATE; guard it with
-- statement-level triggers. (0001 is never edited.)
CREATE TRIGGER events_no_truncate
    BEFORE TRUNCATE ON events
    FOR EACH STATEMENT EXECUTE FUNCTION events_append_only();

CREATE TRIGGER pack_versions_no_truncate
    BEFORE TRUNCATE ON pack_versions
    FOR EACH STATEMENT EXECUTE FUNCTION events_append_only();

CREATE TRIGGER pack_files_no_truncate
    BEFORE TRUNCATE ON pack_files
    FOR EACH STATEMENT EXECUTE FUNCTION events_append_only();

-- After how many days a proof behind a "Done" is due to be played again
-- (decision 0007, pull request 14). NULL: the project asks for no such
-- reminder. A setting, kept with the project's name.
ALTER TABLE project_names
    ADD COLUMN play_again_after_days INTEGER DEFAULT 30
        CHECK (play_again_after_days > 0);

#!/usr/bin/env bash
# Builds the repository `search_editing_screenshots.tscn` types in: three
# files that mention "token" (src/session.rs, src/login.rs, notes.md with a
# single match) in two commits.
#
#   tests/visual/search_editing_prep.sh <new directory>
#
# The directory must not exist: the script only ever writes inside it.
set -euo pipefail

repo="${1:?usage: search_editing_prep.sh <new directory>}"
if [ -e "$repo" ]; then
	echo "search_editing_prep: $repo exists; pass a new directory" >&2
	exit 2
fi
mkdir -p "$repo/src"
cd "$repo"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
git init -q -b main .
git config commit.gpgsign false

commit() {
	git add -A
	GIT_AUTHOR_NAME="Ada Lovelace" GIT_AUTHOR_EMAIL="ada@example.com" GIT_AUTHOR_DATE="$1" \
	GIT_COMMITTER_NAME="Ada Lovelace" GIT_COMMITTER_EMAIL="ada@example.com" GIT_COMMITTER_DATE="$1" \
		git commit -q -m "$2"
}

cat > src/session.rs <<'RS'
use std::time::{Duration, Instant};

/// A signed-in user's session.
pub struct Session {
    pub user: String,
    pub token: String,
    pub expires: Instant,
}

impl Session {
    pub fn new(user: &str, token: &str) -> Self {
        Session {
            user: user.to_string(),
            token: token.to_string(),
            expires: Instant::now() + Duration::from_secs(3600),
        }
    }

    pub fn is_valid(&self) -> bool {
        Instant::now() < self.expires
    }
}
RS
cat > src/login.rs <<'RS'
use crate::session::Session;

pub fn login(user: &str, password: &str) -> Option<Session> {
    if password.is_empty() {
        return None;
    }
    let token = format!("{user}:{}", password.len());
    Some(Session::new(user, &token))
}
RS
printf '# Notes\n\nRotate the token every hour.\nAsk about single sign-on.\n' > notes.md
commit "2026-11-02T10:00:00+01:00" "Add sessions and login"

sed -i 's/Duration::from_secs(3600)/Duration::from_secs(7200)/' src/session.rs
commit "2026-11-03T10:00:00+01:00" "Keep sessions for two hours"

git log --oneline

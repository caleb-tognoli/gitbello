#!/usr/bin/env bash
# Builds the repository `search_screenshots.tscn` captures: a few source
# files and docs that mention "token" (one of them a minified line of 3000
# characters), a CSV of 12,000 "item" rows to hit the 10,000-match cap, two
# commits (the second renames the token type), a local edit that adds a
# token line, a staged rename of the guide, an untracked notes file and an
# ignored build log.
#
#   tests/visual/search_prep.sh <new directory>
#
# The directory must not exist: the script only ever writes inside it.
set -euo pipefail

repo="${1:?usage: search_prep.sh <new directory>}"
if [ -e "$repo" ]; then
	echo "search_prep: $repo exists; pass a new directory" >&2
	exit 2
fi
mkdir -p "$repo/src/auth" "$repo/web" "$repo/docs" "$repo/data"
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

cat > src/auth/session.rs <<'EOF'
use std::collections::HashMap;
use std::time::{Duration, Instant};

const IDLE_LIMIT: Duration = Duration::from_secs(900);

/// A signed-in user and the token that proves it.
pub struct Session {
    pub user: String,
    pub token: String,
    pub seen: Instant,
}

pub struct Store {
	sessions: HashMap<String, Session>,
}

impl Store {
    pub fn new() -> Self {
        Store { sessions: HashMap::new() }
    }

    /// Starts a session for `user` and returns its token.
    pub fn open(&mut self, user: &str) -> String {
        let token = format!("{user}-{}", self.sessions.len());
        self.sessions.insert(token.clone(), Session {
            user: user.to_owned(),
            token: token.clone(),
            seen: Instant::now(),
        });
        token
    }

    /// The session of `token`, unless it has been idle too long.
    pub fn find(&mut self, token: &str) -> Option<&Session> {
        let session = self.sessions.get_mut(token)?;
        if session.seen.elapsed() > IDLE_LIMIT {
            return None;
        }
        session.seen = Instant::now();
        Some(session)
    }

    pub fn close(&mut self, token: &str) {
        self.sessions.remove(token);
    }
}
EOF

cat > src/auth/login.rs <<'EOF'
use super::session::Store;

pub enum LoginError {
    UnknownUser,
    WrongPassword,
}

/// Checks the password and opens a session; the caller keeps the token.
pub fn login(store: &mut Store, user: &str, password: &str) -> Result<String, LoginError> {
    if user.is_empty() {
        return Err(LoginError::UnknownUser);
    }
    if password.len() < 8 {
        return Err(LoginError::WrongPassword);
    }
    Ok(store.open(user))
}

pub fn logout(store: &mut Store, token: &str) {
    store.close(token);
}
EOF

cat > web/app.js <<'EOF'
const TOKEN_KEY = "session-token";

export function saveToken(token) {
  localStorage.setItem(TOKEN_KEY, token);
}

export function loadToken() {
  return localStorage.getItem(TOKEN_KEY);
}

export async function request(path) {
  const token = loadToken();
  const response = await fetch(path, { headers: { Authorization: `Bearer ${token}` } });
  if (response.status === 401) {
    localStorage.removeItem(TOKEN_KEY);
  }
  return response.json();
}
EOF

# One minified line: the match sits deep inside it.
{
	printf 'var a=function(){'
	for i in $(seq 1 120); do printf 'var v%d=%d;' "$i" "$i"; done
	printf 'function refresh(t){return fetch("/auth",{body:t}).then(function(r){return r.token})};'
	for i in $(seq 121 240); do printf 'var v%d=%d;' "$i" "$i"; done
	printf '};\n'
} > web/vendor.min.js

cat > docs/guide.md <<'EOF'
# Signing in

Signing in opens a session and gives the browser a token. The token is kept in
local storage and sent with every request.

## Signing out

Signing out removes the token. A token idle for fifteen minutes stops working.
EOF

{
	echo "name,count"
	for i in $(seq 1 12000); do echo "item-$i,$((i % 7))"; done
} > data/items.csv

cat > README.md <<'EOF'
# Search demo

A small app with sessions and tokens.
EOF
commit "2026-10-02T10:00:00+02:00" "Add sessions and login"

sed -i 's/    pub seen: Instant,/    pub seen: Instant,\n    pub created: Instant,/' src/auth/session.rs
sed -i 's/            seen: Instant::now(),/            seen: Instant::now(),\n            created: Instant::now(),/' src/auth/session.rs
commit "2026-10-20T15:30:00+02:00" "Remember when a session started"

# Not committed: a refresh helper, and an untracked note.
cat >> src/auth/login.rs <<'EOF'

/// A new token for a session that is still alive.
pub fn refresh(store: &mut Store, token: &str) -> Option<String> {
    let user = store.find(token)?.user.clone();
    store.close(token);
    Some(store.open(&user))
}
EOF
cat > notes.txt <<'EOF'
TODO: rotate the token on every refresh.
EOF
# A rename in its folder, staged (Search's row reads `docs/guide.md → sign-in.md`).
git mv docs/guide.md docs/sign-in.md
# Ignored build output that mentions a token (Include ignored).
mkdir -p build
printf 'build/\n' > .git/info/exclude
printf 'warn: token expired for ada\n' > build/server.log
echo "search_prep: built $repo"

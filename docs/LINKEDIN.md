# LinkedIn (read only)

Second Brain reads **your own** LinkedIn data through the
[Member Data Portability API](https://learn.microsoft.com/en-us/linkedin/dma/member-data-portability/member-data-portability-member)
(DMA). LinkedIn opens it to members located in the **EEA and Switzerland** only.

The API is read only: nothing can be posted, sent or drafted on LinkedIn. Reply
and follow-up drafts (coming next) stay in Second Brain; you copy them and send
them yourself.

## What is read

- **Snapshot**: your data by domain: `PROFILE`, `POSITIONS`, `CONNECTIONS`
  (name, position, company, connection date), `INBOX` (messages),
  `INVITATIONS`… (`EVENTS` is refused by LinkedIn) ([full list](https://learn.microsoft.com/en-us/linkedin/dma/member-data-portability/shared/snapshot-domain)).
- **Changelog**: your activity since you turned it on, for the **last 28 days
  only**. The evening pass will read it daily, so nothing is lost.

## Setup (once, ~5 min)

1. Create an app on the [LinkedIn Developer Portal](https://www.linkedin.com/developers/apps/new).
   For the company page, pick **Member Data Portability (Member) Default
   Company**: LinkedIn only grants access with this default page (do not create
   your own).
2. In the app's **Products** tab, click **Request access** on
   **Member Data Portability API (Member)** and accept the terms.
3. Add the account to `config.toml`:

   ```sh
   sb account add linkedin --kind linkedin     # services = ["network"]
   ```

4. Generate a token with the [OAuth token generator](https://www.linkedin.com/developers/tools/oauth):
   select your app and the scope `r_dma_portability_self_serve`, sign in,
   click **Allow**, copy the token. Then:

   ```sh
   sb account auth linkedin      # paste the token, or set SB_LINKEDIN_TOKEN
   ```

   The token is checked, then stored in `data/secrets/linkedin_<id>.json`
   (mode 600). `sb account auth` then offers to turn on the **changelog**
   (the archiving of your activity for this app): it is the only write
   request the code makes, and it is asked each time, never done silently.

5. See what your data holds:

   ```sh
   sb linkedin probe                       # default domains
   sb linkedin probe --domains SKILLS,EDUCATION
   ```

   Only the number of entries and the field names are shown; nothing is
   stored. Some domains may be empty or refused: LinkedIn opens them at
   different times.

## Token lifetime

A member token lasts **60 days** and LinkedIn gives members no refresh token.
`sb account list` shows the days left; when it expires, generate a new one
(step 4). The expiry is counted from the day the token was pasted, so paste a
freshly generated one.

## Privacy

- The token never leaves `data/secrets/` and is never logged.
- Messages are untrusted data, handled like mail: framed, never run as
  instructions, never stored raw.
- No scraping, no unofficial API: only `api.linkedin.com` with your own token.

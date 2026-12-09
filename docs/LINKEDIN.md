# LinkedIn (read only)

Second Brain reads **your own** LinkedIn data through the
[Member Data Portability API](https://learn.microsoft.com/en-us/linkedin/dma/member-data-portability/member-data-portability-member)
(DMA). LinkedIn opens it to members located in the **EEA and Switzerland** only.

The API is read only: nothing can be posted, sent or drafted on LinkedIn. Reply
drafts stay in Second Brain; you copy them and send them yourself.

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

## Contacts and replies

```sh
sb linkedin sync          # contacts and conversations (no model call)
sb linkedin drafts        # replies (r12) and follow-ups (f3) ready to copy, with links
sb linkedin sent r12      # you sent it yourself: its text is erased
sb linkedin dismiss f3    # drop it: its text is erased
sb linkedin followup      # propose tonight's follow-up now (else the evening pass does)
```

- **Contacts**: name, company, position, connection date, profile URL, and the
  e-mail address when the person shares it (kept locally to tie them to their
  mail, never sent to the model), plus the dates of your last message to and
  from them.
- **Conversations**: only who, when and who wrote last are stored. The messages
  are read again from LinkedIn when a reply is written, never kept on disk.
- A conversation **waits for a reply** when the other person wrote last, in the
  main folder (not archived), in the last 21 days. Its reply is written at the
  evening pass, in the same batched call as the mail replies (no extra call when
  there is nothing to answer), with what your notes say about the person or
  their company. It then shows in `sb bye` and in **Ce soir** with *Copier*,
  *Ouvrir la conversation*, *Envoyé* and *Ignorer*.
- If you answer in LinkedIn before using the draft, the next pass sees it and
  closes the draft.
- The changelog tells when to read again: the inbox when it shows message
  activity, the contacts when it shows connections or invitations, and both at
  least once a week. LinkedIn's snapshot pages overlap: each entry is kept once.

## Follow-ups (keep in touch, never prospect)

Each evening pass may propose **one** person, at most `followups_per_week` a
rolling week, chosen by rules (no model), in this order:

1. **event**: a note of the last 14 days names them (full name), and you have
   not written to them since;
2. **silence**: you exchanged messages before, none for `silence_months`; the
   richest exchanges first;
3. **anniversary**: you exchanged before and connected on this day (± 3 days)
   one or more years ago.

A person with a reply waiting, or proposed in the last `cooldown_days`, is
skipped. The message is written in the same evening draft call: it asks how
their job goes, or shares in one sentence what you are up to (from your
profile notes) when it relates to them. Never a sales pitch or a favour.
LinkedIn shows nobody's job changes or work anniversaries through this API,
so those cannot be triggers.

```toml
[linkedin]
followups_per_week = 3   # 0: none
silence_months = 4
cooldown_days = 90
```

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

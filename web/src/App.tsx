import { useEffect, useState } from "react";
import type { Account } from "./api.ts";
import { Entry } from "./Entry.tsx";
import { Session } from "./session.ts";
import { Shell } from "./Shell.tsx";
import { forgetAccount, loadAccount, loadPreferences, saveAccount } from "./store.ts";
import { type Entry as EntryLink, parseEntry } from "./text.ts";
import { RecoveryCode } from "./ui.tsx";

function takeEntryLink(): EntryLink {
  const link = parseEntry(location.hash);
  if (location.hash) history.replaceState(null, "", location.pathname);
  return link;
}

const entryLink = takeEntryLink();
addEventListener("hashchange", () => location.reload());

function openSession(): Session | undefined {
  const account = loadAccount();
  if (!account) return undefined;
  if (entryLink.invite && !entryLink.link) account.invite = entryLink.invite;
  return new Session(account, loadPreferences());
}

export function App() {
  const [session, setSession] = useState(openSession);
  const [recoveryCode, setRecoveryCode] = useState<string>();
  const [linking, setLinking] = useState(Boolean(entryLink.link));

  const dropLink = () => {
    delete entryLink.link;
    setLinking(false);
  };

  useEffect(() => {
    const { rooms } = entryLink;
    if (!session || linking || !rooms) return;
    delete entryLink.rooms;
    void session.acceptRooms(rooms);
  }, [session, linking]);

  const enter = (account: Account, code?: string, rooms?: string) => {
    entryLink.rooms = rooms ?? entryLink.rooms;
    forgetAccount();
    saveAccount(account);
    dropLink();
    setRecoveryCode(code);
    setSession(new Session(account, loadPreferences()));
  };

  if (!session || linking) {
    return (
      <Entry
        link={entryLink}
        current={session?.account.name}
        onCancel={dropLink}
        onEnter={enter}
      />
    );
  }
  return (
    <>
      <Shell
        session={session}
        onForget={() => {
          entryLink.rooms = session.pendingRooms;
          void session.signOut();
          forgetAccount();
          setSession(undefined);
        }}
        onRecoveryCode={setRecoveryCode}
      />
      {recoveryCode && (
        <RecoveryCode code={recoveryCode} onClose={() => setRecoveryCode(undefined)} />
      )}
    </>
  );
}

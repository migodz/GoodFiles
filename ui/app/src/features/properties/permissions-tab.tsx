import type { Permissions } from "@goodfiles/contracts";
import { Button, tip } from "@goodfiles/kit";
import { Check } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { type Account, accountsOf, shared } from "./model";
import css from "./permissions-tab.module.css";
import { Row, Waiting } from "./rows";
import type { Subject } from "./store";

interface Found {
  /** Empty when they differ, or Windows does not know. */
  owner: string;
  accounts: readonly Account[];
}

/** Each of them is a question of its own; for more, Windows has its own window. */
const MOST = 100;

async function find({ items }: Subject): Promise<Found> {
  if (items.length > MOST) return { owner: "", accounts: [] };
  const all: Permissions[] = await Promise.all(
    items.map((item) => call("shell.permissions", { item })),
  );
  const [first] = all;
  return {
    owner: all.every(({ owner }) => owner === first?.owner) ? (first?.owner ?? "") : "",
    accounts: shared(all.map(accountsOf)),
  };
}

const RIGHTS = [
  ["full", "permissionFull"],
  ["modify", "permissionModify"],
  ["read", "permissionRead"],
] as const;

interface Props {
  subject: Subject;
  onError: (error: unknown) => void;
}

export function PermissionsTab({ subject, onError }: Props) {
  const { t } = useText();
  const [found, setFound] = useState<Found>();
  useEffect(() => {
    let wanted = true;
    const read = () =>
      find(subject).then(
        (now) => wanted && setFound(now),
        (error: unknown) => {
          if (!wanted) return;
          setFound((last) => last ?? { owner: "", accounts: [] });
          onError(error);
        },
      );
    void read();
    // They are changed in a window of Windows, and this one comes back after it.
    addEventListener("focus", read);
    return () => {
      wanted = false;
      removeEventListener("focus", read);
    };
  }, [subject, onError]);
  const advanced = () =>
    call("shell.systemProperties", { items: [...subject.items], page: "security" }).catch(onError);
  return (
    <>
      <Row label={t("properties.owner")}>{found?.owner}</Row>
      {found?.accounts.length !== 0 && (
        <table className={css.table}>
          <thead>
            <tr>
              <th scope="col">{t("properties.permissionAccount")}</th>
              {RIGHTS.map(([right, label]) => (
                <th key={right} scope="col">
                  {t(`properties.${label}`)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {found ? (
              found.accounts.map((account) => (
                <tr key={account.name}>
                  <th scope="row" {...tip(account.name, { cut: true })}>
                    {account.name}
                  </th>
                  {RIGHTS.map(([right]) => (
                    <td key={right}>
                      {account[right] ? (
                        <Check size={16} role="img" aria-label={t("properties.allowed")} />
                      ) : (
                        <span className={css.none}>{t("properties.notAllowed")}</span>
                      )}
                    </td>
                  ))}
                </tr>
              ))
            ) : (
              <tr>
                <th scope="row">
                  <Waiting />
                </th>
              </tr>
            )}
          </tbody>
        </table>
      )}
      {!subject.inBin && (
        <div className={css.advanced}>
          <Button onClick={() => void advanced()}>{t("properties.permissionAdvanced")}</Button>
        </div>
      )}
    </>
  );
}

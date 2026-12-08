import { useEffect, useMemo, useState } from "react";
import type { Address, Contact } from "../types";
import { useT } from "../context";
import * as api from "../api";
import { Icon } from "./Icon";
import { SenderAvatar } from "./SenderAvatar";
import { avatarColor, initials } from "../utils";

/**
 * 通讯录（常用联系人）：收发过邮件的人自动记录，按往来次数排序。
 * 左边是列表（可搜索），右边是选中联系人的详情和操作。
 */
export function ContactsPane(props: {
  showSenderIcons: boolean;
  onCompose: (to: Address) => void;
  onShowMail: (email: string) => void;
  onToast: (msg: string, kind?: "error") => void;
}) {
  const { t } = useT();
  const [all, setAll] = useState<Contact[] | null>(null);
  const [query, setQuery] = useState("");
  const [sel, setSel] = useState<string | undefined>();

  const load = () =>
    api
      .listContacts("")
      .then(setAll)
      .catch((e) => {
        setAll([]);
        props.onToast(String(e), "error");
      });
  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const list = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!all) return [];
    return q ? all.filter((c) => c.email.includes(q) || (c.name ?? "").toLowerCase().includes(q)) : all;
  }, [all, query]);
  const cur = all?.find((c) => c.email === sel);

  const remove = async (c: Contact) => {
    try {
      await api.deleteContact(c.email);
      setAll((prev) => (prev ?? []).filter((x) => x.email !== c.email));
      setSel(undefined);
    } catch (e) {
      props.onToast(String(e), "error");
    }
  };

  return (
    <>
      <section className="list-pane contacts-pane">
        <header className="list-head drag-host">
          <div className="drag-strip" data-tauri-drag-region aria-hidden="true" />
          <div className="list-title-row">
            <h2 className="list-title">{t("contacts")}</h2>
            <span className="list-count">{all?.length || ""}</span>
          </div>
          <div className="ct-search">
            <Icon name="search" size={14} />
            <input value={query} placeholder={t("contactsSearch")} onChange={(e) => setQuery(e.target.value)} />
          </div>
        </header>
        <div className="list-scroll">
          {all && list.length === 0 && (
            <div className="empty-state">
              <div className="empty-art" aria-hidden="true">
                <Icon name="user" size={30} strokeWidth={1.4} />
              </div>
              <div className="empty-title">{query ? t("contactsNoMatch") : t("contactsEmpty")}</div>
              {!query && <div className="empty-hint">{t("contactsEmptyHint")}</div>}
            </div>
          )}
          {list.map((c) => {
            const label = c.name || c.email;
            return (
              <button key={c.email} className={`ct-row${sel === c.email ? " active" : ""}`} onClick={() => setSel(c.email)} onDoubleClick={() => props.onCompose(c)}>
                <SenderAvatar className="ct-avatar" email={c.email} initials={initials(label)} color={avatarColor(c.email)} enabled={props.showSenderIcons} />
                <span className="ct-main">
                  <span className="ct-name">{label}</span>
                  {c.name && <span className="ct-email">{c.email}</span>}
                </span>
                <span className="ct-count">{t("contactsCount", { n: c.count })}</span>
              </button>
            );
          })}
        </div>
      </section>

      <section className="reader-pane reader-empty ct-detail">
        <header className="reader-toolbar r2-tb reader-empty-bar drag-host">
          <div className="drag-strip" data-tauri-drag-region aria-hidden="true" />
        </header>
        {cur ? (
          <div className="ct-card">
            <SenderAvatar className="ct-avatar big" email={cur.email} initials={initials(cur.name || cur.email)} color={avatarColor(cur.email)} enabled={props.showSenderIcons} />
            <div className="ct-card-name">{cur.name || cur.email}</div>
            {cur.name && <div className="ct-card-email">{cur.email}</div>}
            <div className="ct-card-count">{t("contactsCountLong", { n: cur.count })}</div>
            <div className="ct-actions">
              <button className="btn primary" onClick={() => props.onCompose(cur)}>
                <Icon name="compose" size={14} /> {t("contactsWrite")}
              </button>
              <button className="btn" onClick={() => props.onShowMail(cur.email)}>
                <Icon name="mail" size={14} /> {t("contactsMail")}
              </button>
            </div>
            <div className="ct-actions secondary">
              <button
                className="btn small"
                onClick={() =>
                  void navigator.clipboard
                    .writeText(cur.email)
                    .then(() => props.onToast(t("copied")))
                    .catch((e) => props.onToast(String(e), "error"))
                }
              >
                {t("contactsCopy")}
              </button>
              <button className="btn small ct-del" onClick={() => void remove(cur)}>
                {t("contactsDelete")}
              </button>
            </div>
            <p className="ct-note">{t("contactsDeleteHint")}</p>
          </div>
        ) : (
          <>
            <div className="empty-art big" aria-hidden="true">
              <Icon name="user" size={44} strokeWidth={1.2} />
            </div>
            <div className="empty-title">{t("contactsPick")}</div>
            <div className="empty-hint">{t("contactsPickHint")}</div>
          </>
        )}
      </section>
    </>
  );
}

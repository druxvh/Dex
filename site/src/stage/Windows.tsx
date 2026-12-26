/** Simple windows for the screen under the headline. They belong to no real application. */

import { motion } from "motion/react";
import type { ReactNode } from "react";
import { Icon, type IconName } from "../../../ui/src/lib/Icon";
import { middleOf, switchTheme, useTheme } from "../theme";
import type { AppName, Desk } from "./scenes";

const POP = { type: "spring", stiffness: 420, damping: 32 } as const;

type WindowProps = { name: AppName; children: ReactNode };

function Frame({ name, children }: WindowProps) {
  return (
    <motion.div
      className="window"
      data-app={name}
      initial={{ opacity: 0, scale: 0.94, y: 14 }}
      animate={{ opacity: 1, scale: 1, y: 0 }}
      exit={{ opacity: 0, scale: 0.97, transition: { duration: 0.14 } }}
      transition={POP}
    >
      <div className="window-bar">
        <i />
        <i />
        <i />
        <span>{name}</span>
      </div>
      {children}
    </motion.div>
  );
}

const today = new Date();
const inThisPlace = (options: Intl.DateTimeFormatOptions, date = today) =>
  new Intl.DateTimeFormat(undefined, options).format(date);

const LETTERS = [
  ["Anna Berg", "Lunch today?", "11:42"],
  ["Trail club", "Sunday’s route", "10:15"],
  ["Jonas", "The photos from the lake", "09:30"],
];

function Mail({ reply, isSent }: Desk) {
  return (
    <Frame name="Mail">
      <div className="mail">
        <ul className="mail-list">
          {LETTERS.map(([from, about, time], index) => (
            <li key={from} data-open={index === 0}>
              <b>{from}</b>
              <time>{time}</time>
              <span>{about}</span>
            </li>
          ))}
        </ul>
        <div className="mail-letter">
          <header className="mail-head">
            <span className="mail-face">A</span>
            <div className="mail-from">
              <b>Lunch today?</b>
              <small>Anna Berg</small>
            </div>
            <span className="mail-button" data-spot="reply">
              Reply
            </span>
          </header>
          <p className="mail-words">
            Are we still on for 12:30, at the place by the station? I’ll get us a table at the
            window.
          </p>
          {reply !== null && (
            <motion.div
              className="mail-reply"
              initial={{ opacity: 0, y: 14 }}
              animate={{ opacity: 1, y: 0 }}
              transition={POP}
            >
              <div className="mail-text" data-spot="text">
                {reply}
                {!isSent && <span className="caret" />}
              </div>
              <span className="mail-send" data-spot="send" data-sent={isSent}>
                {isSent ? "Sent" : "Send"}
              </span>
            </motion.div>
          )}
        </div>
      </div>
    </Frame>
  );
}

const PACKING = ["Tent, and the good pegs", "Coffee", "A map, for once"];

const Notes = () => (
  <Frame name="Notes">
    <div className="notes">
      <h4>A weekend at the lake</h4>
      <ul>
        {PACKING.map((thing, index) => (
          <li key={thing} data-done={index < 2}>
            {thing}
          </li>
        ))}
      </ul>
    </div>
  </Frame>
);

/** The days of this month, with nothing before the first. */
const MONTH = (() => {
  const [year, month] = [today.getFullYear(), today.getMonth()];
  const before = (new Date(year, month, 1).getDay() + 6) % 7;
  const days = new Date(year, month + 1, 0).getDate();
  return Array.from({ length: before + days }, (_, index) => index - before + 1);
})();

const Calendar = () => (
  <Frame name="Calendar">
    <div className="calendar">
      <div className="calendar-month">
        <h4>{inThisPlace({ month: "long", year: "numeric" })}</h4>
        <ol>
          {MONTH.map((day) => (
            <li key={day} data-today={day === today.getDate()}>
              {day > 0 && day}
            </li>
          ))}
        </ol>
      </div>
      <div className="calendar-day">
        <h4>Today</h4>
        <p className="calendar-plan">
          <b>Lunch with Anna</b>
          12:30
        </p>
        <p className="calendar-plan" data-late="true">
          <b>Pack for the lake</b>
          18:00
        </p>
      </div>
    </div>
  </Frame>
);

const Music = () => (
  <Frame name="Music">
    <div className="music">
      <span className="music-cover" />
      <div className="music-name">
        <b>Slow water</b>
        <small>Valley Radio</small>
        <span className="music-line">
          <i />
        </span>
      </div>
      <span className="music-bars">
        <i />
        <i />
        <i />
      </span>
    </div>
  </Frame>
);

const PANES: [string, IconName][] = [
  ["General", "general"],
  ["Sound", "voice"],
  ["Appearance", "appearance"],
  ["Users", "account"],
];

/** Its two choices work: they switch the whole page. */
function Settings() {
  const { theme } = useTheme();
  return (
    <Frame name="Settings">
      <div className="settings-mock">
        <ul>
          {PANES.map(([name, icon]) => (
            <li key={name} data-open={name === "Appearance"}>
              <Icon name={icon} />
              {name}
            </li>
          ))}
        </ul>
        <div className="settings-page">
          <h4>Appearance</h4>
          <p className="settings-note">For the windows, the menus, and this page.</p>
          <div className="settings-choices">
            {(["light", "dark"] as const).map((choice) => (
              <button
                key={choice}
                type="button"
                tabIndex={-1}
                data-spot={choice === "light" ? "Light" : "Dark"}
                data-on={theme === choice}
                data-look={choice}
                onClick={(event) => switchTheme(middleOf(event.currentTarget), choice)}
              >
                <span className="settings-picture">
                  <i className="settings-window" />
                </span>
                {choice === "light" ? "Light" : "Dark"}
              </button>
            ))}
          </div>
        </div>
      </div>
    </Frame>
  );
}

export function AppWindow({ name, desk }: { name: AppName; desk: Desk }) {
  if (name === "Mail") return <Mail {...desk} />;
  if (name === "Notes") return <Notes />;
  if (name === "Calendar") return <Calendar />;
  if (name === "Music") return <Music />;
  return <Settings />;
}

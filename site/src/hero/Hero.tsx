import { useRef } from "react";
import { Logo } from "../Logo";
import { Get } from "../links";
import { Arrow } from "../stage/Pointer";
import { Valley } from "./Valley";

export function Hero() {
  const words = useRef<HTMLDivElement>(null);
  return (
    <section className="hero">
      <Valley words={words} />
      <header>
        <Logo />
      </header>
      <div className="hero-words" ref={words}>
        <h1>
          <span className="spoken">
            {["You", "say", "it."].map((word) => (
              <span key={word}>{word} </span>
            ))}
          </span>
          <Written>Dex does it.</Written>
        </h1>
        <p>
          Dex lives in the notch of your Mac. It sees your screen, then clicks, types and finds
          things for you.
        </p>
        <nav>
          <Get />
          <a className="button" href="#type">
            Try the box
          </a>
        </nav>
      </div>
    </section>
  );
}

/**
 * A line that Dex's pointer writes. The text is there from the start: a window with the text in it
 * slides in from the left while the text slides the other way, so that it stays where it is.
 */
function Written({ children }: { children: string }) {
  return (
    <span className="written">
      <span className="written-window">
        <span className="written-text">{children}</span>
      </span>
      <span className="written-rail" aria-hidden="true">
        <span className="written-hand">
          <Arrow />
          <b>Dex</b>
        </span>
      </span>
    </span>
  );
}

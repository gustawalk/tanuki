import { useEffect, useId, useRef, useState } from "react";
import type { CSSProperties, KeyboardEvent } from "react";
import { createPortal } from "react-dom";

type Option<T extends string> = { value: T; label: string };

export function Select<T extends string>({ label, value, options, onChange, placeholder = "Choose an option" }: {
  label: string;
  value: T;
  options: Option<T>[];
  onChange: (value: T) => void;
  placeholder?: string;
}) {
  const id = useId();
  const control = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<CSSProperties | null>(null);
  const [active, setActive] = useState(0);
  const selected = options.findIndex((option) => option.value === value);

  function open(index: number) {
    const bounds = control.current?.getBoundingClientRect();
    if (!bounds || !options.length) return;
    const { width, left } = bounds;
    const below = innerHeight - bounds.bottom - 12;
    const above = bounds.top - 12;
    const opensUp = below < Math.min(180, options.length * 40) && above > below;
    setActive(Math.max(0, index));
    setPosition({
      width, left,
      top: opensUp ? undefined : bounds.bottom + 5,
      bottom: opensUp ? innerHeight - bounds.top + 5 : undefined,
      maxHeight: Math.min(250, opensUp ? above : below),
    });
  }

  function choose(index: number) {
    const option = options[index];
    if (option) onChange(option.value);
    setPosition(null);
  }

  useEffect(() => {
    if (!position) return;
    function outside(event: PointerEvent) {
      if (event.target instanceof Node &&
          !control.current?.contains(event.target) && !popup.current?.contains(event.target)) setPosition(null);
    }
    function scroll(event: Event) {
      if (event.target !== popup.current) setPosition(null);
    }
    function resize() { setPosition(null); }
    document.addEventListener("pointerdown", outside, true);
    window.addEventListener("scroll", scroll, true);
    window.addEventListener("resize", resize);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("scroll", scroll, true);
      window.removeEventListener("resize", resize);
    };
  }, [position]);

  useEffect(() => {
    if (!position || !popup.current) return;
    const row = popup.current.children[active];
    const bounds = row?.getBoundingClientRect();
    const list = popup.current.getBoundingClientRect();
    if (!bounds) return;
    if (bounds.top < list.top) popup.current.scrollTop += bounds.top - list.top;
    if (bounds.bottom > list.bottom) popup.current.scrollTop += bounds.bottom - list.bottom;
  }, [active, position]);

  function navigate(event: KeyboardEvent<HTMLButtonElement>) {
    if (!options.length) return;
    switch (event.key) {
      case "ArrowDown":
      case "ArrowUp":
        event.preventDefault();
        if (!position) open(selected >= 0 ? selected : event.key === "ArrowDown" ? 0 : options.length - 1);
        else setActive((index) => Math.min(options.length - 1, Math.max(0, index + (event.key === "ArrowDown" ? 1 : -1))));
        break;
      case "Home":
      case "End": {
        const index = event.key === "Home" ? 0 : options.length - 1;
        event.preventDefault();
        if (position) setActive(index); else open(index);
        break;
      }
      case "Enter":
      case " ":
        event.preventDefault();
        if (position) choose(active); else open(selected);
        break;
      case "Escape":
        if (position) {
          event.preventDefault();
          setPosition(null);
        }
        break;
      case "Tab":
        setPosition(null);
        break;
      default: {
        if (event.key.length !== 1 || event.ctrlKey || event.metaKey || event.altKey) break;
        const head = event.key.toLowerCase();
        const start = position ? active : selected;
        for (let offset = 1; offset <= options.length; offset++) {
          const index = (start + offset) % options.length;
          if (options[index].label.toLowerCase().startsWith(head)) {
            event.preventDefault();
            if (position) setActive(index); else open(index);
            break;
          }
        }
      }
    }
  }

  return <div className="select-field">
    <span id={id + "-label"}>{label}</span>
    <button ref={control} type="button" className="select-trigger" role="combobox"
      aria-labelledby={id + "-label"} aria-haspopup="listbox" aria-expanded={!!position}
      aria-controls={position ? id + "-list" : undefined}
      aria-activedescendant={position ? id + "-" + active : undefined}
      disabled={!options.length}
      onClick={() => position ? setPosition(null) : open(selected)}
      onBlur={() => setPosition(null)} onKeyDown={navigate}>
      <span>{options[selected]?.label ?? placeholder}</span>
      <span aria-hidden="true" className="select-chevron" />
    </button>
    {position && createPortal(
      <div ref={popup} id={id + "-list"} role="listbox" aria-labelledby={id + "-label"}
        className="select-options" style={position}>
        {options.map((option, index) => <div id={id + "-" + index} key={option.value} role="option"
          aria-selected={index === selected} data-active={active === index}
          onPointerMove={() => setActive(index)} onMouseDown={(event) => event.preventDefault()}
          onClick={() => choose(index)}>
          <span>{option.label}</span><span aria-hidden="true">{index === selected ? "✓" : ""}</span>
        </div>)}
      </div>, document.body)}
  </div>;
}

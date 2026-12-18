const paths = {
  terminal: "M4 6h16v12H4z M7 10l2.5 2L7 14 M12 14h4",
  conversation: "M5 4h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H9l-5 3v-3a2 2 0 0 1-1-2V6a2 2 0 0 1 2-2z M7 9h10 M7 13h6",
  inbox: "M6 5h12l3 8v5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-5z M3 13h5l1.5 2h5l1.5-2h5",
  paw: "M12 11c-2.4 0-3.4 2.4-5.2 4.1-2.3 2.4-.3 5.6 2.5 4.8l2.7-.8 2.7.8c2.8.8 4.8-2.4 2.5-4.8C15.4 13.4 14.4 11 12 11z",
  settings: "M10 3h4l.5 2.5 1.7 1 2.4-.8 2 3.4-1.8 1.7v2.1l1.8 1.7-2 3.4-2.4-.8-1.7 1L14 21h-4l-.5-2.8-1.7-1-2.4.8-2-3.4 1.8-1.7v-2.1L3.4 9.1l2-3.4 2.4.8 1.7-1z M15 12a3 3 0 1 0-6 0 3 3 0 0 0 6 0z",
  plug: "M9 3v5m6-5v5M7 8h10v4a5 5 0 0 1-10 0zM12 17v4",
  sliders: "M4 6h3m4 0h9 M4 12h9m4 0h3 M4 18h3m4 0h9 M7 4v4m6 2v4m-6 2v4",
  info: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0z M12 11v5m0-8v.1",
  refresh: "M20 11a8 8 0 1 0-2 6.3 M20 5v6h-6",
  arrow: "M5 12h14m-5-5 5 5-5 5",
  up: "M12 18V6m-4 4 4-4 4 4",
};

export function UiIcon({ name, size = 17, className }: {
  name: keyof typeof paths;
  size?: number;
  className?: string;
}) {
  return <svg className={className} width={size} height={size} viewBox="0 0 24 24" fill="none"
    stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round"
    aria-hidden="true" focusable="false">
    {name === "paw" ? <g fill="currentColor" stroke="none">
      <circle cx="4.4" cy="9.3" r="1.8" />
      <circle cx="9.3" cy="6.2" r="2" />
      <circle cx="14.7" cy="6.2" r="2" />
      <circle cx="19.6" cy="9.3" r="1.8" />
      <path d={paths.paw} />
    </g> : <path d={paths[name]} />}
  </svg>;
}

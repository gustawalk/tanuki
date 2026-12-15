import Markdown from "react-markdown";

export function ReplyMarkdown({ text }: { text: string }) {
  return <div className="notice-reply">
    <Markdown skipHtml components={{
      a: ({ children }) => <span>{children}</span>,
      img: ({ alt }) => <>{alt}</>,
    }}>{text}</Markdown>
  </div>;
}

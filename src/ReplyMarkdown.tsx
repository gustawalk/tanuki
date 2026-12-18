import { memo } from "react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import "./ReplyMarkdown.css";

export const ReplyMarkdown = memo(function ReplyMarkdown({ text }: { text: string }) {
  return <div className="notice-reply">
    <Markdown skipHtml remarkPlugins={[remarkGfm]} components={{
      table: ({ children }) => (
        <div className="reply-table" role="region" aria-label="Response table" tabIndex={0}>
          <table>{children}</table>
        </div>
      ),
      a: ({ children }) => <span>{children}</span>,
      img: ({ alt }) => <>{alt}</>,
    }}>{text}</Markdown>
  </div>;
});

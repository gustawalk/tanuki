import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { ReplyMarkdown } from "../src/ReplyMarkdown";

test("renders common Markdown in replies", () => {
  const html = renderToStaticMarkup(
    <ReplyMarkdown text={"# Ready\n\n- **word**\n- *emphasis* and `code`"} />,
  );
  expect(html).toContain("<h1>Ready</h1>");
  expect(html).toContain("<li><strong>word</strong></li>");
  expect(html).toContain("<li><em>emphasis</em> and <code>code</code></li>");
});

test("does not render raw HTML or activate links and images", () => {
  const html = renderToStaticMarkup(
    <ReplyMarkdown text={"<script>raw</script>\n\n[link](javascript:example) ![alt](https://example.com/image)"} />,
  );
  expect(html).not.toContain("<script");
  expect(html).not.toContain("href=");
  expect(html).not.toContain("src=");
  expect(html).toContain("<span>link</span> alt");
});

// Older planners sometimes added an agency budget to the creative brief.
// Keep the full reply available separately. Neither the quote nor approvals
// are ever parsed from chat text.
const price =
  /(?:[$¥￥€£]|USD|CNY|RMB|JPY)\s*\d|\d[\d.,]{0,30}\s*(?:万?元|円|美金|美元|USD|CNY|JPY|dollars?)/i;
const budget =
  /预算|费用|估价|报价|成本|預算|予算|費用|見積|料金|budget|costs?|production pric(?:e|ing)|estimate/i;
const heading = /^(?:#{1,6}[ \t]+|\*\*[^*\n]{1,100}\*\*[:：]?[ \t]*$)/m;

export function storyboardReply(content: string) {
  if (!price.test(content) || !budget.test(content)) return content;
  const visible = content
    .split(/(?=^(?:#{1,6}[ \t]+|\*\*[^*\n]{1,100}\*\*[:：]?[ \t]*$))/m)
    .map((section) => {
      const title = section.split("\n", 1)[0];
      if (heading.test(title) && budget.test(title) && price.test(section))
        return "";
      // Keep a retail price in the ad even if the next line mentions the budget.
      return section
        .replace(/(?:^[ \t]*\|[^\n]*(?:\n|$))+/gm, (table) =>
          price.test(table) && budget.test(table) ? "" : table,
        )
        .split("\n")
        .filter((line) => !price.test(line) || !budget.test(line))
        .join("\n");
    })
    .join("");
  return visible === content ? content : visible.trim();
}

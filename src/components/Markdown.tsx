import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";

/** Respuestas de los agentes con formato (encabezados, listas, código, tablas). */
export function Markdown({ text }: { text: string }) {
  return (
    <div className="md text-[13.5px] leading-relaxed text-ink selectable">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={{
          a: ({ children, href }) => (
            <span className="text-sky-300 underline decoration-sky-300/40" title={href}>
              {children}
            </span>
          ),
        }}
      >
        {text}
      </ReactMarkdown>
    </div>
  );
}

import { Component, type ReactNode } from "react";

/** Si algo de la interfaz falla, muestra el error en vez de una pantalla negra. */
export class ErrorBoundary extends Component<{ children: ReactNode; onReset?: () => void }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error) {
    console.error("[colmena] error de interfaz", error);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="mx-auto max-w-xl px-8 py-16">
        <p className="text-[15px] font-semibold text-rose-200">Algo falló al mostrar esta vista</p>
        <pre className="mt-3 whitespace-pre-wrap rounded-lg bg-rose-500/10 p-3 font-mono text-[12px] text-rose-200 ring-1 ring-rose-500/30 selectable">
          {this.state.error.message}
        </pre>
        <button
          className="mt-4 rounded-md bg-panel-2 px-3 py-1.5 text-[13px] ring-1 ring-line hover:bg-[#232731]"
          onClick={() => {
            this.setState({ error: null });
            this.props.onReset?.();
          }}
        >
          Volver
        </button>
      </div>
    );
  }
}

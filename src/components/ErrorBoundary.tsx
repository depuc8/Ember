import { Component, type ErrorInfo, type ReactNode } from "react";
import { reportError } from "../lib/reportError";
import { Button } from "./ui/Button";

interface Props {
  children: ReactNode;
  /** What failed, for the message: "Ember", "The chat panel". */
  name?: string;
  /** Fill the whole window rather than the panel it guards. */
  fullScreen?: boolean;
}

interface State {
  error: Error | null;
}

/**
 * Catches an error thrown while drawing its children and shows what went
 * wrong in their place, so one broken panel does not blank the window.
 * "Try again" draws the children afresh; "Reload" starts the UI over.
 */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    reportError(`${this.props.name ?? "The UI"} failed to draw: ${error.message}`, [
      error.stack,
      info.componentStack,
    ]);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;

    return (
      <div
        role="alert"
        className={
          this.props.fullScreen
            ? "flex h-full flex-col items-center justify-center gap-3 bg-zinc-950 p-8 text-center"
            : "flex h-full min-h-0 flex-col items-center justify-center gap-3 p-6 text-center"
        }
      >
        <p className="text-sm font-medium text-zinc-200">
          {this.props.name ?? "Ember"} ran into a problem and could not be shown.
        </p>
        <pre className="max-h-40 max-w-full overflow-auto whitespace-pre-wrap break-words rounded-md bg-zinc-900 px-3 py-2 text-left font-mono text-[11px] text-zinc-400">
          {error.message || String(error)}
        </pre>
        <div className="flex gap-2">
          <Button onClick={() => this.setState({ error: null })}>Try again</Button>
          <Button variant="primary" onClick={() => window.location.reload()}>
            Reload
          </Button>
        </div>
      </div>
    );
  }
}

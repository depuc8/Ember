import { BookOpen } from "lucide-react";

export function ArticleViewer() {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-2 px-6 text-center">
      <BookOpen size={26} className="text-zinc-700" />
      <p className="text-sm text-zinc-400">No article open</p>
      <p className="text-xs text-zinc-600">Articles from your libraries open here.</p>
    </div>
  );
}

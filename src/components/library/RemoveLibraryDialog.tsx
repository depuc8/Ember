import { useState } from "react";
import { formatBytes } from "../../lib/format";
import type { Library } from "../../lib/ipc";
import { useLibrariesStore } from "../../store/libraries";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

interface RemoveLibraryDialogProps {
  library: Library;
  onClose: () => void;
}

/**
 * Confirms removing an archive from the library. Deleting the file is only
 * offered for archives Ember manages, and never happens unless ticked.
 */
export function RemoveLibraryDialog({ library, onClose }: RemoveLibraryDialogProps) {
  const remove = useLibrariesStore((s) => s.remove);
  const [deleteFile, setDeleteFile] = useState(false);
  const [busy, setBusy] = useState(false);

  const canDelete = library.managed && library.file_exists;
  const name = library.title ?? library.file_name;

  const confirm = async () => {
    setBusy(true);
    await remove(library.id, canDelete && deleteFile);
    onClose();
  };

  return (
    <Modal title="Remove library" onClose={onClose} className="w-[26rem]">
      <div className="space-y-3 px-4 py-4">
        <p className="text-xs leading-relaxed text-zinc-300">
          Remove <span className="font-medium text-zinc-100">{name}</span> from your library?
        </p>
        <p className="selectable break-all font-mono text-[11px] text-zinc-500">{library.path}</p>

        {canDelete ? (
          <label className="flex cursor-pointer items-start gap-2 text-xs text-zinc-300">
            <input
              type="checkbox"
              checked={deleteFile}
              onChange={(e) => setDeleteFile(e.target.checked)}
              className="mt-0.5 accent-ember-600"
            />
            <span>
              Also delete the file from disk
              {library.size_bytes !== null && (
                <span className="text-zinc-500"> ({formatBytes(library.size_bytes)})</span>
              )}
            </span>
          </label>
        ) : (
          <p className="text-[11px] text-zinc-500">
            {library.file_exists
              ? "The file stays on disk. Ember only deletes archives it downloaded or that are in its own folder."
              : "The file is already gone from disk."}
          </p>
        )}
      </div>

      <div className="flex justify-end gap-2 border-t border-zinc-700/60 px-4 py-3">
        <Button onClick={onClose} disabled={busy}>
          Cancel
        </Button>
        <Button variant="primary" onClick={() => void confirm()} disabled={busy}>
          {canDelete && deleteFile ? "Remove and delete file" : "Remove"}
        </Button>
      </div>
    </Modal>
  );
}

import { useCallback, useEffect, useRef, useState } from "react";
import { call, runTask, type TaskDone, type TaskProgress } from "./api";

/** Loads data from a command; `reload` refreshes it. */
export function useCommand<T>(cmd: string, args?: Record<string, unknown>, deps: unknown[] = []) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [loading, setLoading] = useState(true);
  const argsRef = useRef(args);
  argsRef.current = args;
  const reload = useCallback(() => {
    setLoading(true);
    call<T>(cmd, argsRef.current)
      .then((d) => {
        setData(d);
        setError(null);
      })
      .catch(setError)
      .finally(() => setLoading(false));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cmd, ...deps]);
  useEffect(reload, [reload]);
  return { data, error, loading, reload };
}

/** A cancellable background task with progress. */
export function useTask<R>() {
  const [id, setId] = useState<string | null>(null);
  const [progress, setProgress] = useState<TaskProgress | null>(null);
  const [result, setResult] = useState<TaskDone<R> | null>(null);
  const [error, setError] = useState<unknown>(null);
  const started = useRef(0);

  const start = useCallback((cmd: string, args: Record<string, unknown>) => {
    setResult(null);
    setError(null);
    setProgress(null);
    started.current = Date.now();
    const t = runTask<R>(call<string>(cmd, args), setProgress);
    t.id.then(setId).catch(setError);
    t.done.then((d) => {
      setResult(d);
      setId(null);
    });
  }, []);

  const cancel = useCallback(() => {
    if (id) call("cancel_task", { id }).catch(() => {});
  }, [id]);

  return { running: id !== null, progress, result, error, start, cancel, startedAt: started.current };
}

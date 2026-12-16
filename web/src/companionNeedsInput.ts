import { useEffect, useState } from "react";
import { loadProactive, PROACTIVE_POLL_MS } from "./companionProactive";
import { proactiveTasks } from "./companionTasks";

/**
 * How many of the companion's tasks wait on the user (Needs input), read
 * from the server every PROACTIVE_POLL_MS while `enabled`: the count its
 * phone entry shows. The same tasks as its window's Tasks view.
 */
export function useCompanionNeedsInput(enabled: boolean): number {
  const [count, setCount] = useState(0);
  useEffect(() => {
    if (!enabled) {
      setCount(0);
      return;
    }
    let live = true;
    const load = () =>
      void loadProactive().then((state) => {
        if (!live) return;
        setCount(
          proactiveTasks(state, []).filter((task) => task.status === "input")
            .length,
        );
      });
    load();
    const timer = setInterval(load, PROACTIVE_POLL_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [enabled]);
  return count;
}

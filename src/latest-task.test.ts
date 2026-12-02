import { describe, expect, it, vi } from "vitest";
import { LatestTask } from "./latest-task";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

describe("latest image loading", () => {
  it("bounds concurrent decodes and coalesces rapid navigation", async () => {
    const first = deferred<string>();
    const last = deferred<string>();
    const work = vi.fn((name: string) => name === "one" ? first.promise : last.promise);
    const accept = vi.fn();
    const discard = vi.fn();
    const task = new LatestTask(work, accept, vi.fn(), discard);
    task.request("one");
    task.request("two");
    task.request("three");
    expect(work).toHaveBeenCalledTimes(1);
    first.resolve("old blob");
    await first.promise;
    expect(discard).toHaveBeenCalledWith("old blob");
    expect(work).toHaveBeenCalledTimes(2);
    expect(work).toHaveBeenLastCalledWith("three");
    last.resolve("new blob");
    await last.promise;
    expect(accept).toHaveBeenCalledExactlyOnceWith("new blob", "three");
  });

  it("ignores errors for superseded images and accepts the newest error", async () => {
    const first = deferred<string>();
    const last = deferred<string>();
    const reject = vi.fn();
    const task = new LatestTask((name: string) => name === "one" ? first.promise : last.promise, vi.fn(), reject);
    task.request("one");
    task.request("two");
    first.reject("old error");
    await first.promise.catch(() => {});
    expect(reject).not.toHaveBeenCalled();
    last.reject("current error");
    await last.promise.catch(() => {});
    expect(reject).toHaveBeenCalledExactlyOnceWith("current error", "two");
  });

  it("releases stale results when a new folder is opened", async () => {
    const result = deferred<string>();
    const accept = vi.fn();
    const discard = vi.fn();
    const task = new LatestTask(() => result.promise, accept, vi.fn(), discard);
    task.request("image");
    task.invalidate();
    result.resolve("blob");
    await result.promise;
    expect(accept).not.toHaveBeenCalled();
    expect(discard).toHaveBeenCalledWith("blob");
  });
});

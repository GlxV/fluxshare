import { expect, it } from "vitest";
import { upsert, label, bytes } from "./share";
it("separa envio e confirmação", () => {
  const d = {
    name: "a",
    id: "1",
    size: 10,
    bytes: 10,
    traffic: 10,
    done: true,
    confirmed: false,
    active: false,
  };
  expect(label(d)).toBe("Envio concluído");
  expect(label({ ...d, confirmed: true })).toContain("confirmada");
  expect(label({ ...d, done: false })).toBe("Interrompido");
});
it("atualiza a sessão sem duplicar registros", () => {
  const row = {
    name: "demo",
    id: "a",
    views: 0,
    completed: 0,
    traffic: 0,
    lan: true,
    time: 1,
  };
  expect(upsert([row], { ...row, views: 2 })).toEqual([{ ...row, views: 2 }]);
  expect(bytes(1024 ** 3)).toBe("1 GiB");
});

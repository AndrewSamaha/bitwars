import { expect, it } from "vitest";
import { zodResolver } from "@hookform/resolvers/zod";
import { PlayerLoginSchema } from "../src/features/users/schema/player/playerLogin";

it("uses the locked Zod schema with the form resolver without changing login validation", async () => {
  const resolve = zodResolver(PlayerLoginSchema);
  const options = { fields: {}, shouldUseNativeValidation: false };
  expect(await resolve({ name: "Commander", color: "blue" }, undefined, options)).toEqual({
    errors: {}, values: { name: "Commander", color: "blue" },
  });
  // This intentionally invalid runtime form input must still report its field error.
  // @ts-expect-error color is required, including by the inferred resolver type
  const invalid = await resolve({ name: "Commander" }, undefined, options);
  expect(invalid.values).toEqual({});
  expect(invalid.errors).toMatchObject({ color: { type: "invalid_type" } });
  expect(PlayerLoginSchema.safeParse({ name: 42, color: "blue" }).success).toBe(false);
  expect(PlayerLoginSchema.parse({ name: "", color: "", unrelated: true })).toEqual({ name: "", color: "" });
});

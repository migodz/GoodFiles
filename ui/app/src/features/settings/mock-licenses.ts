import { startParams } from "../../core/params";
import type { Licenses } from "./license-list";

const paragraphs = (count: number) =>
  Array.from(
    { length: count },
    (_, i) =>
      `${i + 1}. This is sample text in the place of a licence. The list that ships with the
   application has the original texts, with line breaks where their authors made them.`,
  ).join("\n\n");

const mit = (holder: string) => `MIT License

Copyright (c) ${holder}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.`;

const texts = [mit("the sample authors"), paragraphs(60), paragraphs(8)];
const kinds: [license: string, text: number[]][] = [
  ["MIT", [0]],
  ["MIT OR Apache-2.0", [0]],
  ["(Apache-2.0 OR MIT) AND BSD-3-Clause", [1, 0, 2]],
  ["OFL-1.1", [2]],
];
const items = Array.from({ length: 146 }, (_, i) => {
  const [license, text] = kinds[i % kinds.length] ?? ["MIT", [0]];
  const name = `sample-library-${String(i + 1).padStart(3, "0")}`;
  return {
    name,
    version: `${i % 4}.${i % 13}.${i % 7}`,
    license,
    text,
    ...(i === 4 && { onDemand: true }),
  };
});

let fails = startParams.state === "licenses-fail";

export default async function sample(): Promise<Licenses> {
  await new Promise((done) => setTimeout(done, 40));
  if (fails) {
    fails = false;
    throw new Error("sample failure");
  }
  return { texts, items };
}

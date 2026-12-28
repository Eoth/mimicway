// A small client of examples/language-model.json, to copy from: it reads a streamed answer piece by piece, and tells
// apart the failures an application has to live with. No package needed, only Node 22 or later. With the pack
// imported in a Mimicway:
//
//   node examples/language-model-client.mjs http://localhost:7342/dha3h/model/v1

/** The model refused: rate limit, wrong key, overload. `retryAfter` is in seconds, null when the answer has none. */
export class Refused extends Error {
  constructor(status, message, retryAfter) {
    super(message);
    this.status = status;
    this.retryAfter = retryAfter;
  }
}

/** The connection was lost before the end; `text` is what had arrived. */
export class Interrupted extends Error {
  constructor(text) {
    super('the stream was cut before its end');
    this.text = text;
  }
}

/** Nothing came for `patience` milliseconds. */
export class TooSlow extends Error {}

/**
 * The text a model answers to `question`, read as a stream. `onPiece` gets each piece as it arrives, and `scenario`
 * asks the mock for one of its failures.
 */
export async function ask(base, question, { seed = 1, scenario, patience = 2000, onPiece = () => {} } = {}) {
  const waiting = new AbortController();
  let timer;
  const stillThere = () => {
    clearTimeout(timer);
    timer = setTimeout(() => waiting.abort(), patience);
  };
  let text = '';
  try {
    stillThere();
    const response = await fetch(`${base}/chat/completions`, {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        authorization: 'Bearer any-key',
        ...(scenario && { 'x-mimicway-scenario': scenario }),
      },
      body: JSON.stringify({
        model: 'mock-large',
        messages: [{ role: 'user', content: question }],
        seed,
        stream: true,
      }),
      signal: waiting.signal,
    });
    if (!response.ok) {
      const { error } = await response.json();
      const retryAfter = response.headers.get('retry-after');
      throw new Refused(response.status, error.message, retryAfter && Number(retryAfter));
    }
    const decoder = new TextDecoder();
    let pending = '';
    for await (const bytes of response.body) {
      stillThere();
      pending += decoder.decode(bytes, { stream: true });
      const events = pending.split('\n\n');
      pending = events.pop();
      for (const event of events) {
        const data = event.replace(/^data: /, '');
        if (data === '[DONE]') return text;
        const piece = JSON.parse(data).choices[0]?.delta.content ?? '';
        text += piece;
        if (piece) onPiece(piece);
      }
    }
    // The response ended, without the mark that says the answer is whole.
    throw new Interrupted(text);
  } catch (error) {
    if (error instanceof Refused || error instanceof Interrupted) throw error;
    if (waiting.signal.aborted) throw new TooSlow(`nothing came for ${patience} ms`);
    if (text) throw new Interrupted(text);
    throw error;
  } finally {
    clearTimeout(timer);
  }
}

if (process.argv[1] && import.meta.url.endsWith(process.argv[1].split(/[\\/]/).pop())) {
  const base = process.argv[2] ?? 'http://localhost:7342/dha3h/model/v1';
  const question = 'What is a mock?';
  await ask(base, question, { onPiece: (piece) => process.stdout.write(piece) });
  console.log(`\nThe same answer again: ${await ask(base, question)}`);
  for (const scenario of ['rate-limited', 'overloaded', 'wrong-key', 'slow-first-token', 'stream-cut']) {
    try {
      await ask(base, question, { scenario });
      console.log(`${scenario}: answered`);
    } catch (error) {
      console.log(`${scenario}: ${error.constructor.name}, ${error.message}`);
    }
  }
}

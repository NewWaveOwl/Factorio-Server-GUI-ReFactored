import assert from 'node:assert/strict';
import test from 'node:test';
import {readServerList} from './servers.mjs';

test('a busy list after sign-in reports a retry until an actual list arrives', async () => {
    const busy = await readServerList(async () => {
        throw Object.assign(new Error('Another operation is in progress'), {status: 409});
    });
    assert.equal(busy.result, null);
    assert.match(busy.status, /Retrying/);
    const empty = await readServerList(async () => ({servers: []}));
    assert.deepEqual(empty.result.servers, []);
    assert.equal(empty.status, '');
});

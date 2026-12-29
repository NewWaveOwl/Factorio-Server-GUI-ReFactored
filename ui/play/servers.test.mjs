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

for (const status of [403, 503]) {
    test(`a ${status} response never becomes an empty server list`, async () => {
        const failed = await readServerList(async () => {
            throw Object.assign(new Error('List unavailable'), {status});
        });
        assert.equal(failed.result, null);
        assert.match(failed.status, /Could not refresh/);
        assert.match(failed.status, /Retrying/);
    });
}

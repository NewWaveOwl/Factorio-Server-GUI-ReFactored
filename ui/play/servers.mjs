// A busy or unavailable list is distinct from a successful empty response.
export async function readServerList(api) {
    try {
        return {result: await api('servers'), status: ''};
    } catch (error) {
        const status = error.status === 409
            ? 'Another operation is in progress. Retrying the server list…'
            : 'Could not refresh the server list. Retrying…';
        return {result: null, status};
    }
}

// Native dialogs work with paths. The browser picker returns the bytes of files
// the user selected, and exports use a temporary object URL.
export function pickFiles(accept, multiple) {
    return new Promise((resolve, reject) => {
        const input = document.createElement("input");
        input.type = "file";
        input.accept = accept;
        input.multiple = multiple;
        input.hidden = true;
        input.oncancel = () => { input.remove(); resolve([]); };
        input.onchange = async () => {
            const files = Array.from(input.files);
            input.remove();
            try {
                const result = [];
                for (const file of files) result.push([file.name, new Uint8Array(await file.arrayBuffer())]);
                resolve(result);
            } catch (error) { reject(error); }
        };
        document.body.append(input);
        input.click();
    });
}

export function downloadFile(name, type, bytes) {
    const url = URL.createObjectURL(new Blob([bytes], {type}));
    const link = document.createElement("a");
    link.href = url;
    link.download = name;
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export async function copyImage(bytes) {
    const blob = new Blob([bytes], {type: "image/png"});
    await navigator.clipboard.write([new ClipboardItem({"image/png": blob})]);
}

const warnBeforeUnload = event => {
    event.preventDefault();
    event.returnValue = "";
};
export function setUnsaved(dirty) {
    if (dirty) window.addEventListener("beforeunload", warnBeforeUnload);
    else window.removeEventListener("beforeunload", warnBeforeUnload);
}

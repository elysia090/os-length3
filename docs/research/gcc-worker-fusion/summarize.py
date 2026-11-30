"""Check recorded observations, or normalize and check fresh raw runs."""
import argparse
import json
from pathlib import Path
from statistics import median

ORDER = "C1 N1 N2 C2 C3 N3 C4 N4 N5 C5 C6 N6 N7 C7".split()
COLD = ("loaderToVerifiedObjectMs", "navigationToVerifiedObjectMs")
OBJECT_SHA256 = "03383876076b673b555043f98f27d16c2e24e2f7f078d22113eda2fb2a40a04a"
if not __debug__:
    raise RuntimeError("verification cannot run with optimized Python")


def normalize(name, trial):
    run, excluded, prep = trial["run"], trial["negative"], trial["prep"]
    return dict(
        id=name, chrome=trial["chrome"], preparedMs=prep["preparedTime"],
        encodedToolchainBytes=prep["encodedBytes"],
        preparedModules=prep["stats"]["wasms"], lateCarrierModules=run["parts"],
        requestToResultMs=run["requestToResultMs"], workerSetupMs=run["setupMs"],
        workerRunMs=run["runMs"], instanceKinds=run["instanceKinds"],
        status=run["status"], objectBytes=run["rawObjectBytes"],
        objectSha256=run["resultSHA256"], tableCalls=run["tableCalls"],
        compile=run["profile"]["compile"], translate=run["profile"]["translate"],
        lateModules=run["profile"]["modules"], rawReads=run["rawReads"],
        requestResources=run["resources"], banned=run["banned"],
        missingAssemblerErrno=excluded["omittedErrno"],
        missingAssemblerStatus=excluded["status"],
        missingAssemblerObjectBytes=excluded["rawObjectBytes"],
        missingAssemblerObjectAbsent=excluded["absent"],
        **{key: trial[key] for key in COLD if key in trial},
    )


def validate(trials):
    assert [trial["id"] for trial in trials] == ORDER
    assert len({trial["chrome"] for trial in trials}) == 1
    for trial in trials:
        control = trial["id"].startswith("C")
        assert trial["objectSha256"] == OBJECT_SHA256 and trial["objectBytes"] == 1344
        assert trial["status"] == 0 and not any(trial["tableCalls"].values())
        for key in ("compile", "translate", "lateModules", "rawReads", "requestResources", "banned"):
            assert not trial[key], key
        assert trial["missingAssemblerErrno"] == 8 and trial["missingAssemblerStatus"] != 0
        assert not trial["missingAssemblerObjectBytes"] and trial["missingAssemblerObjectAbsent"]
        assert sum(trial["instanceKinds"].values()) == (728 if control else 16)
        assert trial["lateCarrierModules"] == (687 if control else 4)
        assert trial["preparedModules"] == (694 if control else 11)


def summarize(trials):
    result = {}
    for metric in ("requestToResultMs", "workerSetupMs", *COLD):
        control, candidate = [
            sorted((trial["id"], trial[metric]) for trial in trials
                   if trial["id"].startswith(arm) and metric in trial)
            for arm in ("C", "N")
        ]
        assert len(control) == len(candidate) == (4 if metric in COLD else 7)
        old = [value for _, value in control]
        new = [value for _, value in candidate]
        result[metric] = dict(
            nPerArm=len(old), controlMedianMs=median(old), newMedianMs=median(new),
            percentChange=(median(new) / median(old) - 1) * 100,
            newFasterPairs=sum(n < c for n, c in zip(new, old)),
            controlMs=old, newMs=new,
        )
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=Path, help="raw browser measurement directory")
    args = parser.parse_args()
    if args.runs is not None:
        trials = [normalize(name, json.loads((args.runs / (name + ".json")).read_text())) for name in ORDER]
    else:
        trials = json.loads(Path(__file__).with_name("evidence").joinpath("measurements.json").read_text())
    validate(trials)
    print(json.dumps(summarize(trials), indent=2))

import json
import os
import pickle
import shutil
import timeit
import uuid
import warnings
from pathlib import Path
from calibrationtools.azure_batch_executor import AzureBatchExecutor
from calibrationtools.calibration_results import CalibrationResults, Particle

import polars as pl
from calibrationtools import (
    ABCSampler,
    AdaptMultivariateNormalVariance,
    IndependentKernels,
    MultivariateNormalKernel,
    Particle,
    SeedKernel,
)
from dotenv import load_dotenv
import requests
from requests.exceptions import HTTPError
from us import states
import numpy as np
from particle_reader import ParticleReader

import json
import subprocess
from typing import Any

from importation import ImportationModel, get_linelist_data
from mrp import MRPModel
from cfa.cloudops import CloudClient
import copy

from ixa_epi_covid.config_parser import CovidModelConfig, ParticlesToParams
from ixa_epi_covid.covid_model import CovidModel

#========================#
# functions ------------
#========================#
def fill_in_tasks(
        command_vec:list[str],
        mounts: list[dict[str, Any]],
        container_name: str
) -> list[dict[str, Any]]:
    tasks_result:list[dict[str, Any]] = []
    for c_str in command_vec:
        tmp_cmd_dict = {
            "command_line": c_str,
            "mounts": mounts, 
            "full_container_name": container_name,
        }
        tasks_result.append(copy.deepcopy(tmp_cmd_dict))
    return tasks_result

def write_scenarios_from_calibration_results(
        calibration_results_file_path: Path,
        config: CovidModelConfig,
        local_input_dir: Path
) -> None:
    """
    Write the inputs for the projection model based on the calibration results.

    Args:
        calibration_results (dict): The calibration results containing the best parameters.
        config (dict): The configuration dictionary.
        input_dir (str): The directory where the input files will be written.

    Returns:
        None
    """
    with open(calibration_results_file_path, "rb") as fp:
        results: CalibrationResults = pickle.load(fp)
    
    
    
    particles = results.posterior_particles.particles
    
    counter = 0
    if local_input_dir.exists():
        return
    for particle_index, particle in enumerate(particles):
        params = config.particles_to_params(particle)
        seed = params["ixa_inputs"]["epimodel.GlobalParams"]["seed"]
        particle_dir = local_input_dir / f"{counter}.{seed}"            
        particle_file = particle_dir / "input.json"
        with open(particle_file, "w") as pf:
            json.dump(params, pf, indent=4, default=lambda o: int(o) if isinstance(o, np.int64) else o)
        counter += 1


#========================#
# Setup-------------
#========================#
_ = load_dotenv()
with open("experiments/phase2/input/scenario_config.json", "r") as file:
    scenario_config = json.load(file)

full_image_container_name = f"{
os.getenv('AZURE_CONTAINER_REGISTRY_ACCOUNT')
}.azurecr.io/{scenario_config["repo_name"]}:{scenario_config["tag"]}"
pool_input_dir = "scenario_input_etr"
pool_output_dir = "scenario_output_etr"
test_job_name = "phase2-projection-job-test"

unique_suffix = str(uuid.uuid4().int)[:8]
test_job_name = f"{test_job_name}-{unique_suffix}"


with open(scenario_config['ixa_default_params_file'], "r") as f:
    ixa_defaults = json.load(f)

ixa_defaults["epimodel.GlobalParams"]["synth_population_file"] = "/input/in.csv"
ixa_defaults["epimodel.GlobalParams"]["imported_cases_timeseries"]["filename"] = "/input/importation_test.csv"

importation_inputs = {
    "state": scenario_config["state"],
    "year": scenario_config["year"],
    "symptomatic_reporting_prob": scenario_config[
        "symptomatic_reporting_prob"
    ],
}
# THE FILES ARE READ FROM A BLOB STORAGE. PROBABLY. 
model_test_inputs = {
    "ixa_inputs": ixa_defaults,
    "config_inputs": scenario_config,
    "importation_inputs": importation_inputs
}
input_dir = Path(scenario_config["input_dir"])
input_dir.mkdir(parents=True, exist_ok=True)
with open(input_dir / "model_test_input.json", "w") as f:
    json.dump(model_test_inputs, f, indent=4)

task_mounts = [
    {
        "source": pool_output_dir,
        "target": scenario_config["output_dir"]
    },
    {
        "source": pool_input_dir,
        "target": scenario_config["input_dir"]
    }]

#==========================#
# create projection input---------
#==========================#

# Load environment files, defaults, and setup configurations ---------------------
config_a = CovidModelConfig(
    config_file="experiments/phase2/input/prod-scen-a-config.yaml",
    target_data = None
)
config_b = CovidModelConfig(
    config_file="experiments/phase2/input/prod-scen-b-config.yaml",
    target_data = None
)
config_c = CovidModelConfig(
    config_file="experiments/phase2/input/prod-scen-c-config.yaml",
    target_data = None
)
config_d = CovidModelConfig(
    config_file="experiments/phase2/input/prod-scen-d-config.yaml",
    target_data = None
)
config_e = CovidModelConfig(
    config_file="experiments/phase2/input/prod-scen-e-config.yaml",
    target_data = None
)

config_dict = {"A": config_a, "B": config_b, "C": config_c, "D": config_d, "E": config_e}
# Update ixa overrides ----------------------------------------------
# Users may specify a SYNTH_POP_FILE of their choosing in the .env file, which will then be copied into the local repo input path for running
# Otherwise, the default population file is used, and can be created automatically using the create_synthetic_population package if it does not already exist at the specified path
ixa_overrides = {}
ixa_overrides.update({"synth_population_file": "/input/in.csv"})
PRIORS_FILE = "experiments/phase2/input/priors.json"
for scenario in config_dict.keys():
    config = config_dict[scenario]
    config.set_priors(priors_file=PRIORS_FILE)
    config.update_ixa_params(ixa_overrides)
    config.set_mrp_defaults(
        output_dir=f"experiments/phase2/scenarios/phase_2_final_v1/{scenario}",
        outputs_to_read=[
            "aggregated_deaths_report",
            "current_hospitalizations_report",
            "attack_rate_report",
        ],
    )
    config.set_reader()

    calibration_results_file_path = Path("experiments/phase2/calibration/phase_2_final_v1/results.pkl")
    local_input_dir = Path(f"experiments/phase2/scenarios/phase_2_final_v1/{scenario}/simulations/")

    write_scenarios_from_calibration_results(calibration_results_file_path, config, local_input_dir)

#==========================#
# Submit jobs---------
#==========================#
# covid_model = CovidModel()

cc = CloudClient()
# cc.create_pool(
#     pool_name=scenario_config["pool_name"],
#     container_image_name=full_image_container_name,
#     mounts=[
#         {"source": scenario_config['blob_container_input_name'], "target": pool_input_dir},
#         {"source": scenario_config["blob_container_output_name"], "target": pool_output_dir}
#     ],
#     autoscale=True,
#     max_autoscale_nodes=100,
#     cache_blobfuse=False,
# )

# scenario_dir = Path("experiments/phase2/scenarios/phase_2_final_v1")
# cc.upload_folders(
#     folder_names=[scenario_dir],
#     container_name=scenario_config["blob_container_input_name"],
#     create_new_folder=True
# )

# # Create job
# cc.create_job(
#     job_name=test_job_name,
#     pool_name=scenario_config["pool_name"],
#     save_logs_to_blob=scenario_config["blob_container_output_name"],
#     logs_folder="logs",
#     mark_complete_after_tasks_run=True,
#     task_retries=1,
# )

# task_cmds = []
# for scenario in scenario_dir.iterdir():
#     for particle_dir in (scenario / "simulations").iterdir():
#         if particle_dir.is_dir():
#             input_file_path = f"/input/{particle_dir / 'input.json'}"
#             task_cmds.append(
#                 f"python3 -c \"from ixa_epi_covid.covid_model import CovidModel; "
#                 f"CovidModel().simulate_azure('{input_file_path}')\""
#             )


# task_list = fill_in_tasks(
#     command_vec=task_cmds,
#     mounts=task_mounts,
#     container_name=full_image_container_name)

# max_tasks_per_submission = 100

# for i in range(0, len(task_list), max_tasks_per_submission):
#     batch_tasks = task_list[i:i + max_tasks_per_submission]
#     task_out = cc.add_task_collection(
#         tasks=batch_tasks,
#         job_name=test_job_name
#     )


# # Monitor job progress
# a = cc.monitor_job(
#     job_name=test_job_name,
#     timeout = 60,
#     download_task_output=True,
# )

# print(task_out)

cc.download_folder(
    src_path="experiments/phase2/scenarios/phase_2_final_v1/",
    dest_path="experiments/phase2/scenarios/phase_2_final_v1/",
    container_name=scenario_config["blob_container_input_name"],
    exclude_extensions= [".csv"],
    verbose=False
)

# Delete job
# cc.delete_job(job_name=test_job_name)
